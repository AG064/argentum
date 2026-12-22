# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 AG064
import base64
import struct
import unittest

from computer_use_fixture import session


def run(*answers):
    out = []
    it = iter(answers)
    session(lambda _: next(it), out.append)
    return [base64.b64decode(v.split(",", 1)[1]) for v in out if v.startswith("data:")]


class TestFixture(unittest.TestCase):
    def test_denied_capture(self):
        self.assertEqual(run("no"), [])

    def test_click_and_independent_denial(self):
        a, b, c = run("OBSERVE FIXTURE", "click 8 8", "yes", "click 8 8", "no", "quit")
        self.assertEqual(struct.unpack(">II", a[16:24]), (96, 48))
        self.assertNotEqual(a, b)
        self.assertEqual(b, c)

    def test_bounds_and_text(self):
        a, b, c, d = run("OBSERVE FIXTURE", "click 96 48", "type test", "no",
                         "type test", "yes", "quit")
        self.assertEqual(a, b)
        self.assertEqual(b, c)
        self.assertNotEqual(c, d)

    def test_control_text_rejected(self):
        a, b = run("OBSERVE FIXTURE", "type hello\x1b", "quit")
        self.assertEqual(a, b)
