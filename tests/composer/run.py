#!/usr/bin/env python3
"""Run cargo tests for one composer-v2 feature and assert a minimum pass count.

Usage: run.py <filter|all> <min-passed>
Cargo exits 0 when a filter matches no tests, so both the count and a named test
are required: a vacuously green check must not pass.
"""

import os
import re
import subprocess
import sys

repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
if not os.environ.get("CARGO_TARGET_DIR"):
    shared = os.path.join(os.path.dirname(repo), "lumo-rune", "target")
    if os.path.isdir(shared):
        os.environ["CARGO_TARGET_DIR"] = shared

if len(sys.argv) != 3:
    print("usage: run.py <filter|all> <min-passed>", file=sys.stderr)
    sys.exit(2)

flt, minimum = sys.argv[1], int(sys.argv[2])
cmd = ["cargo", "test", "--offline"] if flt == "all" else ["cargo", "test", "--offline", flt]
proc = subprocess.run(cmd, cwd=repo, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
out = proc.stdout
print(out[-4000:])

results = re.findall(r"test result: ok\. (\d+) passed", out)
passed = sum(int(n) for n in results)
names = re.findall(r"^test (\S+) \.\.\. ok$", out, re.MULTILINE)
if proc.returncode != 0 or not results:
    print(f"FAIL: cargo exit {proc.returncode}, no green result (passed={passed})")
    sys.exit(1)
if passed < minimum:
    print(f"FAIL: {passed} passed, expected at least {minimum}")
    sys.exit(1)
if flt != "all" and not any(flt in name for name in names):
    print(f"FAIL: no test named with '{flt}' ran: {names}")
    sys.exit(1)
print(f"PASS: {passed} passed (min {minimum})")
