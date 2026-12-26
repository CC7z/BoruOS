#!/usr/bin/env python3
"""verify-all.py - Run all BoruOS v2.0 verification suites in one pass."""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
SUITES = [
    "verify-phase3c1.py",
    "verify-phase3c2.py",
    "verify-phase3d.py",
    "verify-phase4.py",
    "verify-tokens.py",
]


def main() -> int:
    parser = argparse.ArgumentParser(description="Run all BoruOS v2.0 verification suites.")
    parser.add_argument(
        "--require-rust-tests",
        action="store_true",
        help="Fail hard if cargo/gtk4 are missing or any Rust binary is missing in verify-phase3c1.py",
    )
    args = parser.parse_args()

    for script in SUITES:
        path = SCRIPTS_DIR / script
        cmd = [sys.executable, str(path)]
        if args.require_rust_tests and script == "verify-phase3c1.py":
            cmd.append("--require-rust-tests")
        print(f"=== Running {script} ===")
        proc = subprocess.run(cmd, check=False)
        if proc.returncode != 0:
            print(f"[verify-all] FAILED in {script} (exit={proc.returncode})", file=sys.stderr)
            return int(proc.returncode)
    print("=== ALL BORUOS v2.0 VERIFICATION SUITES PASSED (0 ERRORS) ===")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
