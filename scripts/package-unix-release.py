#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
"""Assemble the Linux release files, with licenses, from finished builds.

It builds nothing. Run it after `cargo build --release --locked -p argentum-cli
--bin argentum` and `cargo build --release --locked` in crates/argentum-desktop for
the same target. Copy the desktop program next to the CLI as `argentum-desktop`, then
point --target-dir at that build folder.

Linux files: Argentum-<v>-linux-x64.tar.gz (desktop app), argentum-genesis-<v>-
linux-x64.tar.gz (CLI) and argentum_<v>_amd64.deb (both). No file is code signed.
"""

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import tarfile
import tempfile

from release_notices import DESKTOP, ROOT, cargo_metadata, copy_notices

PLATFORMS = {
    "linux-x64": {"target": "x86_64-unknown-linux-gnu", "deb_arch": "amd64"},
}
CLI_DOCS = ("CLI_GUIDE.md", "CHATGPT_SIGN_IN.md", "SUPPORT_MATRIX.md", "NATIVE_DELIVERY.md")
# The packages of Debian and Ubuntu that have the libraries our programs link to.
LIBRARIES = {
    "ld-linux-x86-64.so.2": "libc6 (>= 2.35)",
    "libc.so.6": "libc6 (>= 2.35)",
    "libdl.so.2": "libc6 (>= 2.35)",
    "libm.so.6": "libc6 (>= 2.35)",
    "libpthread.so.0": "libc6 (>= 2.35)",
    "librt.so.1": "libc6 (>= 2.35)",
    "libfontconfig.so.1": "libfontconfig1",
    "libfreetype.so.6": "libfreetype6",
    "libgcc_s.so.1": "libgcc-s1",
    "libstdc++.so.6": "libstdc++6",
    "libwayland-client.so.0": "libwayland-client0",
    "libX11-xcb.so.1": "libx11-xcb1",
    "libX11.so.6": "libx11-6",
    "libxcb.so.1": "libxcb1",
    "libxkbcommon-x11.so.0": "libxkbcommon-x11-0",
    "libxkbcommon.so.0": "libxkbcommon0",
}
# What the window loads by itself when it is there: Wayland, and Vulkan or OpenGL.
LOADED = "git, libegl1, libvulkan1, libwayland-client0, mesa-vulkan-drivers"
NOTICE_FILES = ("LICENSE", "NOTICE.md", "THIRD_PARTY_NOTICES.md")


def run(*command):
    return subprocess.run(command, cwd=ROOT, capture_output=True, text=True,
                          encoding="utf-8", check=True).stdout


def copy_terms(stage):
    for item in NOTICE_FILES:
        shutil.copy(ROOT / item, stage)


def write_provenance(stage, product, version, commit, target):
    (stage / "provenance.json").write_text(
        json.dumps({"product": product, "version": version, "commit": commit,
                    "target": target, "code_signed": False}, indent=2) + "\n",
        encoding="utf-8")


def install_binary(source, destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy(source, destination)
    destination.chmod(0o755)


def make_tarball(stage, output, mtime):
    """A gzip tarball with the folder as its top entry, fixed owners and times."""
    def clean(info):
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        info.mtime = mtime
        info.mode = 0o755 if info.isdir() or info.mode & 0o111 else 0o644
        return info
    with tarfile.open(output, "w:gz", format=tarfile.PAX_FORMAT) as archive:
        archive.add(stage, arcname=stage.name, filter=clean)


def desktop_entry():
    return ("[Desktop Entry]\nType=Application\nName=Argentum\n"
            "Comment=AI coding agent that works on your computer\n"
            "Exec=argentum-desktop\nIcon=argentum\nTerminal=false\n"
            "Categories=Development;IDE;\n")


def needed_packages(*binaries):
    """What the programs link to, read from the programs themselves."""
    found = set()
    for binary in binaries:
        for library in re.findall(r"\(NEEDED\).*\[(.+)\]", run("readelf", "-d", str(binary))):
            if library not in LIBRARIES:
                raise SystemExit(f"Name the Debian package of {library} in LIBRARIES")
            found.add(LIBRARIES[library])
    return ", ".join(sorted(found))


def build_deb(output, version, arch, desktop_binary, cli_binary, notices, mtime):
    with tempfile.TemporaryDirectory() as temporary:
        root = pathlib.Path(temporary) / "root"
        install_binary(cli_binary, root / "usr/bin/argentum")
        install_binary(desktop_binary, root / "usr/bin/argentum-desktop")
        applications = root / "usr/share/applications"
        applications.mkdir(parents=True)
        (applications / "argentum.desktop").write_text(desktop_entry(), encoding="utf-8")
        icons = root / "usr/share/icons/hicolor/256x256/apps"
        icons.mkdir(parents=True)
        shutil.copy(ROOT / "assets/brand/argentum-256.png", icons / "argentum.png")
        doc = root / "usr/share/doc/argentum"
        doc.mkdir(parents=True)
        shutil.copy(ROOT / "LICENSE", doc / "copyright")
        for item in ("NOTICE.md", "THIRD_PARTY_NOTICES.md"):
            shutil.copy(ROOT / item, doc)
        shutil.copytree(notices / "licenses", doc / "licenses")
        shutil.copy(notices / "dependency-notices.json", doc)
        size_kib = sum(p.stat().st_size for p in root.rglob("*") if p.is_file()) // 1024
        control = root / "DEBIAN"
        control.mkdir()
        (control / "control").write_text(
            f"Package: argentum\nVersion: {version}\nArchitecture: {arch}\n"
            "Maintainer: AG064 <contact@ag064.eu>\nSection: devel\nPriority: optional\n"
            f"Installed-Size: {size_kib}\nHomepage: https://github.com/AG064/argentum\n"
            f"Depends: {needed_packages(desktop_binary, cli_binary)}\n"
            f"Recommends: {LOADED}\n"
            "Description: Native workbench and CLI for an AI coding agent\n"
            " Argentum runs a coding agent on your own machine under a persisted\n"
            " workspace policy. This package has the desktop app (argentum-desktop)\n"
            " and the command-line agent (argentum).\n",
            encoding="utf-8")
        for path in root.rglob("*"):
            os.utime(path, (mtime, mtime))
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", str(root),
                        str(output)], check=True, env={**os.environ, "SOURCE_DATE_EPOCH": str(mtime)})


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--platform", choices=sorted(PLATFORMS), required=True)
    parser.add_argument("--target-dir", type=pathlib.Path, required=True,
                        help="Cargo build folder; binaries are read from <dir>/<target>/release")
    parser.add_argument("--output", type=pathlib.Path, required=True)
    arguments = parser.parse_args()
    platform = PLATFORMS[arguments.platform]
    target = platform["target"]
    release = arguments.target_dir / target / "release"
    desktop_binary = release / "argentum-desktop"
    cli_binary = release / "argentum"
    for path in (desktop_binary, cli_binary):
        if not path.is_file():
            raise SystemExit(f"Missing build output {path}")
    metadata = cargo_metadata(ROOT, target)
    version = next(p["version"] for p in metadata["packages"] if p["name"] == "argentum-cli")
    commit = run("git", "rev-parse", "HEAD").strip()
    mtime = int(run("git", "log", "-1", "--format=%ct").strip())
    arguments.output.mkdir(parents=True, exist_ok=True)
    suffix = arguments.platform
    with tempfile.TemporaryDirectory() as temporary:
        temporary = pathlib.Path(temporary)

        desktop = temporary / f"Argentum-{version}-{suffix}"
        desktop.mkdir()
        install_binary(desktop_binary, desktop / "argentum-desktop")
        shutil.copy(ROOT / "assets/brand/argentum-256.png", desktop / "argentum.png")
        (desktop / "argentum.desktop").write_text(desktop_entry(), encoding="utf-8")
        shutil.copy(DESKTOP / "README.md", desktop / "README.md")
        records = copy_notices(desktop, cargo_metadata(DESKTOP, target), "argentum-desktop")
        copy_terms(desktop)
        write_provenance(desktop, "Argentum desktop", version, commit, target)
        make_tarball(desktop, arguments.output / f"{desktop.name}.tar.gz", mtime)

        cli = temporary / f"argentum-genesis-{version}-{suffix}"
        cli.mkdir()
        install_binary(cli_binary, cli / "argentum")
        shutil.copy(ROOT / "README.md", cli / "README.md")
        (cli / "docs").mkdir()
        for item in CLI_DOCS:
            shutil.copy(ROOT / "docs" / item, cli / "docs" / item)
        copy_notices(cli, metadata, "argentum-cli")
        copy_terms(cli)
        write_provenance(cli, "Argentum Genesis", version, commit, target)
        make_tarball(cli, arguments.output / f"{cli.name}.tar.gz", mtime)

        if "deb_arch" in platform:
            arch = platform["deb_arch"]
            build_deb(arguments.output / f"argentum_{version}_{arch}.deb", version, arch,
                      desktop_binary, cli_binary, desktop, mtime)

    for path in sorted(arguments.output.iterdir()):
        print(f"{path.stat().st_size:>12}  {path.name}")
    print(f"{len(records)} desktop dependencies with their licenses")


if __name__ == "__main__":
    main()
