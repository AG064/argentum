#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
"""Assemble the Windows release files, with licenses, from finished builds."""

import argparse
import hashlib
import json
import pathlib
import shutil
import subprocess
import tempfile
import zipfile

from release_notices import DESKTOP, ROOT, cargo_metadata, copy_notices

TARGET = "x86_64-pc-windows-msvc"


def workspace_version():
    """The release version comes from the workspace Cargo.toml, never a constant."""
    metadata = cargo_metadata(ROOT, TARGET)
    return next(p["version"] for p in metadata["packages"] if p["name"] == "argentum-cli")


def check_runtime_free(folder):
    """A clean PC has no Visual C++ runtime, so a binary that needs it will not start."""
    for path in sorted(folder.iterdir()):
        binaries = []
        if path.suffix == ".exe":
            binaries.append((path.name, path.read_bytes()))
        elif path.suffix == ".zip":
            with zipfile.ZipFile(path) as archive:
                binaries.extend(
                    (f"{path.name}:{name}", archive.read(name))
                    for name in archive.namelist()
                    if name.lower().endswith((".exe", ".dll"))
                )
        for name, data in binaries:
            if b"vcruntime140" in data.lower():
                raise SystemExit(f"{name} needs the Visual C++ runtime")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=pathlib.Path, required=True)
    parser.add_argument("--cli", type=pathlib.Path, required=True)
    parser.add_argument("--cli-desktop", type=pathlib.Path, required=True)
    arguments = parser.parse_args()
    arguments.output.mkdir(parents=True)
    version = workspace_version()
    built = ROOT / "artifacts" / "windows-x64"
    name = f"Argentum-{version}-windows-x64"
    with tempfile.TemporaryDirectory() as temporary:
        stage = pathlib.Path(temporary) / name
        stage.mkdir()
        records = copy_notices(stage, cargo_metadata(DESKTOP, TARGET), "argentum-desktop")
        for item in ("argentum-harness.exe", "Argentum.ico", "Argentum.brand.json"):
            shutil.copy(built / item, stage)
        for item in ("LICENSE", "NOTICE.md", "THIRD_PARTY_NOTICES.md"):
            shutil.copy(ROOT / item, stage)
        shutil.copy(DESKTOP / "README.md", stage / "README.md")
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
        (stage / "provenance.json").write_text(
            json.dumps({"product": "Argentum desktop", "version": version, "commit": commit,
                        "target": TARGET, "code_signed": False}, indent=2) + "\n",
            encoding="utf-8",
        )
        with zipfile.ZipFile(arguments.output / f"{name}.zip", "w", zipfile.ZIP_DEFLATED) as archive:
            for path in sorted(stage.rglob("*")):
                if path.is_file():
                    archive.write(path, path.relative_to(stage.parent))
    shutil.copy(built / "argentum-harness.exe", arguments.output / "argentum-harness.exe")
    for folder, target in ((arguments.cli, f"argentum-genesis-{version}-windows-x64.zip"),
                           (arguments.cli_desktop, f"argentum-genesis-desktop-control-{version}-windows-x64.zip")):
        shutil.copy(next(folder.glob("*.zip")), arguments.output / target)
    check_runtime_free(arguments.output)
    rows = []
    for path in sorted(arguments.output.iterdir()):
        rows.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n")
    (arguments.output / "SHA256SUMS.txt").write_text("".join(rows), encoding="ascii", newline="\n")
    print("".join(rows))
    print(f"{len(records)} dependencies with their licenses")


if __name__ == "__main__":
    main()
