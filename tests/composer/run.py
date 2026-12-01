#!/usr/bin/env python3
"""Run cargo tests for one composer-v2 feature and assert a minimum pass count.

Usage: run.py <filter|all> <min-passed>
A filter that matches no tests still makes cargo exit 0, so the count is the
real guard against a vacuously green check.
"""

import os
import re
import subprocess
import sys

os.environ.setdefault("CARGO_TARGET_DIR", "/home/ntlpt24/Master/Projects/lumo-rune/target")

if len(sys.argv) != 3:
    print("usage: run.py <filter|all> <min-passed>", file=sys.stderr)
    sys.exit(2)

flt, minimum = sys.argv[1], int(sys.argv[2])
cmd = ["cargo", "test", "--offline"] if flt == "all" else ["cargo", "test", "--offline", flt]
proc = subprocess.run(cmd, cwd=os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                      text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = proc.stdout
print(out[-4000:])

m = re.findall(r"test result: ok\. (\d+) passed", out)
passed = sum(int(n) for n in m)
if proc.returncode != 0 or not m:
    print(f"FAIL: cargo exit {proc.returncode}, no green result (passed={passed})")
    sys.exit(1)
if passed < minimum:
    print(f"FAIL: {passed} passed, expected at least {minimum}")
    sys.exit(1)
print(f"PASS: {passed} passed (min {minimum})")
