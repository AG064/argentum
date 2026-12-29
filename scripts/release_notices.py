# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
"""The licenses that go into a release file, for package-windows-release.py and
package-unix-release.py."""

import glob
import hashlib
import json
import os
import pathlib
import shutil
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
# A workspace of its own, with its own lock file and Rust version.
DESKTOP = ROOT / "crates" / "argentum-desktop"
THIRD_PARTY = ROOT / "third-party"


def cargo_metadata(folder, target):
    """Read in the folder, where rustup finds the Rust version it needs."""
    command = ["cargo", "metadata", "--locked", "--format-version", "1",
               "--filter-platform", target]
    return json.loads(subprocess.run(command, cwd=folder, capture_output=True, text=True,
                                     encoding="utf-8", check=True).stdout)


def shipped(package):
    """Registry packages, and the copies kept in third-party, need their licenses shipped."""
    manifest = pathlib.Path(package["manifest_path"])
    return bool(package["source"]) or manifest.is_relative_to(THIRD_PARTY)


def dependencies(metadata, root_package):
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    start = next(p["id"] for p in metadata["packages"] if p["name"] == root_package)
    seen, queue = set(), [start]
    while queue:
        current = queue.pop()
        if current in seen:
            continue
        seen.add(current)
        for dependency in nodes[current]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                queue.append(dependency["pkg"])
    return [packages[item] for item in sorted(seen, key=lambda i: packages[i]["name"])
            if shipped(packages[item])]


def retained_text(package, ledger):
    """The license text kept in this repository for a package that ships none itself."""
    called = f"{package['name']} {package['version']}"
    entry = next((e for e in ledger["packages"]
                  if (e["name"], e["version"]) == (package["name"], package["version"])), None)
    if entry is None or entry["declared"] != package["license"]:
        raise SystemExit(f"No license text for {called}. Add it to missing-license-texts.json")
    record = pathlib.Path(package["manifest_path"]).parent / ".cargo_vcs_info.json"
    if json.loads(record.read_text(encoding="utf-8"))["git"]["sha1"] != entry["vcs"]:
        raise SystemExit(f"The license record of {called} is for another revision")
    own = entry if "text" in entry else ledger
    text = THIRD_PARTY / own["text"]
    if hashlib.sha256(text.read_bytes()).hexdigest() != own["text_sha256"]:
        raise SystemExit(f"The kept license text of {called} has changed")
    return text, entry


def copy_notices(stage, metadata, root_package):
    ledger = json.loads((THIRD_PARTY / "missing-license-texts.json").read_text(encoding="utf-8"))
    records = []
    for package in dependencies(metadata, root_package):
        source = os.path.dirname(package["manifest_path"])
        folder = stage / "licenses" / f"{package['name']}-{package['version']}"
        folder.mkdir(parents=True)
        found = []
        for pattern in ("LICEN[CS]E*", "COPYING*", "NOTICE*", "LICENSES/*", "license*"):
            for path in glob.glob(os.path.join(glob.escape(source), pattern)):
                if os.path.isfile(path) and os.path.basename(path) not in found:
                    shutil.copy(path, folder)
                    found.append(os.path.basename(path))
        if not found:
            text, entry = retained_text(package, ledger)
            shutil.copy(text, folder / "LICENSE")
            shutil.copy(package["manifest_path"], folder / "Cargo.toml.upstream")
            (folder / "license-selection.json").write_text(json.dumps(entry, indent=2) + "\n",
                                                           encoding="utf-8")
            found.append("LICENSE")
        records.append({"name": package["name"], "version": package["version"],
                        "license": package.get("license"),
                        "repository": package.get("repository"), "license_files": found})
    (stage / "dependency-notices.json").write_text(json.dumps(records, indent=2) + "\n",
                                                   encoding="utf-8")
    return records
