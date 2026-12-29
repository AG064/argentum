#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
"""Draw the pictures of the README and the documentation site again.

The desktop app draws them itself, with sample data and without showing a window. Build
it with the feature that can do that, then run this on Windows:

    cd crates/argentum-desktop
    cargo build --features pictures
    python ../../scripts/docs-pictures.py PATH/TO/argentum-harness.exe

It needs Pillow (`pip install pillow`), which makes the pictures small.

With --check, nothing is drawn. It only says whether every picture that the pages use is
listed here, and the other way round.
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "docs/site/src"
README = ROOT / "docs/screenshots"

# The picture, and the scene of crates/argentum-desktop/src/pictures.rs that it shows.
GUIDES = {
    "add-provider": "set-add",
    "always-allowed": "set-allowed",
    "appearance": "set-look",
    "approval": "question-dark",
    "bring-in": "set-bring",
    "changed": "edits",
    "changes": "panel-changes",
    "chat": "chat-dark",
    "computer-use": "get-control",
    "context": "panel-context",
    "goal": "goal-dialog",
    "goal-row": "goal-works",
    "liquid-glass": "glass-chat",
    "local-model": "get-model",
    "local-models": "set-local",
    "marketplace": "get-home",
    "marketplace-item": "get-tools",
    "models": "models-dark",
    "pairing": "set-devices",
    "permissions": "set-permissions",
    "plan-first": "planned-dark",
    "server-github": "get-github",
    "start-folder": "start-none",
    "start-permissions": "first-freedom",
    "update": "set-newer",
    "usage": "set-usage",
    "voice": "voice-talks",
    "voices": "set-voice",
    "web-search": "get-web",
    "widgets": "widgets",
    "window": "panel-work",
    "worktree": "place-dark",
}
FRONT = {
    "desktop": "panel-work",
    "desktop-goal": "goal-works",
    "desktop-marketplace": "get-home",
    "desktop-models": "set-models",
    "desktop-new-chat": "home-dark",
    "desktop-steps": "opened-dark",
    "desktop-usage": "set-usage",
}
# Drawn elsewhere: by the terminal and by the Android app.
OTHERS = ("cli-", "android-", "phone-")


def used(pages: list[Path], folder: str) -> set[str]:
    found: set[str] = set()
    for page in pages:
        text = page.read_text(encoding="utf-8")
        found.update(re.findall(rf"{folder}/([a-z0-9-]+)\.(?:png|webp)", text))
    return {name for name in found if not name.startswith(OTHERS)}


def problems() -> list[str]:
    found = []
    for name, listed, pages, folder in (
        ("the guides", GUIDES, sorted(SITE.rglob("*.md")), "images"),
        ("the README", FRONT, [ROOT / "README.md"], "screenshots"),
    ):
        there = used(pages, folder)
        found += [f"{name}: {one} is used and not listed here" for one in sorted(there - set(listed))]
        found += [f"{name}: {one} is listed here and not used" for one in sorted(set(listed) - there)]
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("program", nargs="?", type=Path, help="the desktop app with the feature pictures")
    parser.add_argument("--check", action="store_true", help="only compare the lists with the pages")
    options = parser.parse_args()
    found = problems()
    for one in found:
        print(f"error: {one}")
    if options.check or found:
        return 1 if found else 0
    if not options.program:
        parser.error("name the program that draws the pictures")
    from PIL import Image

    scenes = sorted({*GUIDES.values(), *FRONT.values()})
    with tempfile.TemporaryDirectory() as folder:
        # One process draws a few scenes, so a scene can never disturb many others.
        for start in range(0, len(scenes), 8):
            names = ",".join(scenes[start:start + 8])
            subprocess.run([str(options.program), "--pictures", folder, names], check=True)
        for listed, target in ((GUIDES, SITE / "images"), (FRONT, README)):
            for name, scene in listed.items():
                picture = Image.open(Path(folder) / f"{scene}.png").convert("RGB")
                # Small text in red and green keeps its color only with the sharp way.
                picture.save(target / f"{name}.webp", quality=92, method=6, use_sharp_yuv=True)
    print(f"{len(GUIDES) + len(FRONT)} pictures drawn")
    return 0


if __name__ == "__main__":
    sys.exit(main())
