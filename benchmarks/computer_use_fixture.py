# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
"""User-driven computer-use fixture. Never reads the desktop or sends OS input."""
import base64
import re
import struct
import zlib
from dataclasses import dataclass

WIDTH, HEIGHT = 96, 48


def png(state):
    """Render a synthetic RGB control panel. No external image dependencies."""
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data)))
    raw = bytearray()
    for y in range(HEIGHT):
        raw.append(0)
        for x in range(WIDTH):
            rgb = (30, 30, 40)
            if 8 <= x < 88 and 8 <= y < 22:
                rgb = (28, 180, 90) if state.selected else (160, 90, 45)
            if 8 <= x < 88 and 28 <= y < 40:
                rgb = (40, 100, 210) if x < 8 + len(state.value) else (80, 80, 85)
            raw.extend(rgb)
    header = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


@dataclass
class Panel:
    selected: bool = False
    value: str = ""


def session(read=input, emit=print):
    """The operator, not a model callback, provides each confirmation."""
    if read("Enter OBSERVE FIXTURE to view this synthetic window: ") != "OBSERVE FIXTURE":
        return
    state = Panel()
    while True:
        emit("data:image/png;base64," + base64.b64encode(png(state)).decode("ascii"))
        request = read("Fixture action: click X Y | type TEXT | quit: ")
        if request == "quit":
            return
        click = re.fullmatch(r"click ([0-9]{1,2}) ([0-9]{1,2})", request)
        entry = re.fullmatch(r"type ([A-Za-z0-9 ]{1,80})", request)
        if click:
            x, y = map(int, click.groups())
            if not (8 <= x < 88 and 8 <= y < 22):
                emit("No actionable fixture control here.")
                continue
        elif not entry:
            emit("Invalid fixture action.")
            continue
        if read("Approve this single fixture action: " + request + " [yes/no]? ") != "yes":
            continue
        if click:
            state.selected = not state.selected
        else:
            state.value = entry.group(1)


if __name__ == "__main__":
    try:
        session()
    except (EOFError, KeyboardInterrupt):
        pass
