#!/usr/bin/env python3
"""Stage an independent package. It does not invoke or trust the chosen binary."""
import argparse
import json
from pathlib import Path
import re
import shutil


def package(binary: Path, output: Path, version: str):
    if binary.is_symlink() or not binary.is_file() or not 0 < binary.stat().st_size <= 64 * 1024 * 1024:
        raise ValueError('expected a regular helper binary no larger than 64 MiB')
    if not re.fullmatch(r'(0|[1-9][0-9]{0,4})(\.(0|[1-9][0-9]{0,4})){2}', version):
        raise ValueError('provide a major.minor.patch package version')
    name = 'markdown.export'
    manifest = dict(id=name, version=version, api_version=1, capabilities=[name])
    helper = dict(package_id=name, package_version=version, api_version=1,
                  program='export', args=[], permissions=[],
                  timeout_ms=5000, max_output_bytes=128*1024, max_memory_bytes=64*1024*1024)
    output.mkdir(mode=0o700)
    shutil.copyfile(binary, output/'export')
    (output/'export').chmod(0o700)
    (output/'helper.json').write_text(json.dumps(helper)+'\n')
    (output/'manifest.json').write_text(json.dumps(manifest)+'\n')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('binary', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--version', default='0.1.0')
    args = parser.parse_args()
    package(args.binary, args.output, args.version)
