#!/usr/bin/env python3
"""verify-all.py - Run all BoruOS verification suites (Phase 3C-1, 3C-2, 3D, 4) in one pass."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
SUITES = [
    "verify-phase3c1.py",
    "verify-phase3c2.py",
    "verify-phase3d.py",
    "verify-phase4.py",
]


def main() -> int:
    for script in SUITES:
        path = SCRIPTS_DIR / script
        print(f"=== Running {script} ===")
        proc = subprocess.run([sys.executable, str(path)], check=False)
        if proc.returncode != 0:
            print(f"[verify-all] FAILED in {script} (exit={proc.returncode})", file=sys.stderr)
            return int(proc.returncode)
    print("=== ALL BORUOS v1.0 VERIFICATION SUITES PASSED (0 ERRORS) ===")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
