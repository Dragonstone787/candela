#!/usr/bin/env python3
"""Tests of scripts/check-glibc.py with two small C programs built here.

Usage: python3 scripts/test-check-glibc.py (scripts/test-all.sh runs it)

Both use pidfd_getpid, which came with glibc 2.39: one only if it is there (a weak
symbol, as Rust's library does), one always. Needs a C compiler and glibc 2.39 or
newer to build them; elsewhere the tests are skipped.

With CANDELA_OLD_GLIBC set to the folder of an older glibc's ld-linux-x86-64.so.2 and
libc.so.6 (unpacked from a distribution's libc6 package), the fixed program is also
started with it.
"""

import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("check_glibc", os.path.join(HERE, "check-glibc.py"))
check_glibc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_glibc)

WEAK = r"""
#include <stdio.h>
extern int pidfd_getpid(int) __attribute__((weak));
int main(void) { puts(pidfd_getpid ? "new" : "old"); return 0; }
"""
STRONG = r"""
extern int pidfd_getpid(int);
int main(void) { return pidfd_getpid(-1) == -1 ? 0 : 1; }
"""


def build(folder, name, source):
    """The program, or None when this system can't build it."""
    compiler = shutil.which("cc")
    if compiler is None:
        return None
    c = os.path.join(folder, name + ".c")
    with open(c, "w") as f:
        f.write(source)
    program = os.path.join(folder, name)
    done = subprocess.run([compiler, "-O1", "-o", program, c], capture_output=True)
    return program if done.returncode == 0 else None


class CheckGlibc(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.folder)

    def program(self, name, source):
        program = build(self.folder, name, source)
        if program is None:
            self.skipTest("no C compiler with glibc 2.39 or newer here")
        return program

    def test_a_version_only_weak_functions_need_is_refused_until_fixed(self):
        program = self.program("weak", WEAK)
        self.assertIn("only for weak pidfd_getpid", check_glibc.check(program, False)[0])
        self.assertEqual(check_glibc.check(program, True), [])
        self.assertEqual(check_glibc.check(program, False), [])

    def test_the_fixed_program_needs_no_newer_glibc_and_still_runs(self):
        program = self.program("weak", WEAK)
        check_glibc.check(program, True)
        out = subprocess.run(["readelf", "-V", program], capture_output=True, text=True).stdout
        self.assertNotIn("GLIBC_2.39", out)
        self.assertEqual(subprocess.run([program], capture_output=True, text=True).stdout, "new\n")

    def test_the_fixed_program_starts_with_an_older_glibc(self):
        old = os.environ.get("CANDELA_OLD_GLIBC")
        if not old:
            self.skipTest("CANDELA_OLD_GLIBC isn't set")
        program = self.program("weak", WEAK)
        check_glibc.check(program, True)
        loader = os.path.join(old, "ld-linux-x86-64.so.2")
        done = subprocess.run([loader, "--library-path", old, program], capture_output=True, text=True)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "old\n", ""))

    def test_a_function_that_is_always_called_stops_the_release(self):
        program = self.program("strong", STRONG)
        problems = check_glibc.check(program, True)
        self.assertEqual(len(problems), 1)
        self.assertIn("needs GLIBC_2.39 for pidfd_getpid", problems[0])
        out = subprocess.run(["readelf", "-V", program], capture_output=True, text=True).stdout
        self.assertIn("GLIBC_2.39", out)


if __name__ == "__main__":
    unittest.main()
