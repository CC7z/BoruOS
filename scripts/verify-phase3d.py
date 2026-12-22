#!/usr/bin/env python3
"""verify-phase3d.py - Local & CI verification for Boru OS Phase 3D (BörüStore & BörüApps)."""

from __future__ import annotations

import configparser
import py_compile
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AIROOTFS = ROOT / "iso-profile" / "airootfs"
BORU_UI_DIR = AIROOTFS / "usr" / "lib" / "boru-os" / "boru_ui"
BIN_DIR = AIROOTFS / "usr" / "local" / "bin"
APPS_DIR = AIROOTFS / "usr" / "share" / "applications"

REQUIRED_PACKAGES = {
    "python-requests",
    "python-aiohttp",
    "umu-launcher",
    "flatpak",
    "wine",
    "msitools",
    "waydroid",
    "bubblewrap",
    "mangohud",
    "gtk4",
    "python-gobject",
}

PYTHON_EXES = [
    "boru-store",
    "boru-apps",
]

DESKTOP_EXPECTED = {
    "boru-store.desktop": "BörüStore",
    "boru-apps.desktop": "BörüApps",
}

ANTI_PATTERN_REGEXES = [
    ("box-shadow", re.compile(r"box-shadow", re.IGNORECASE)),
    ("drop-shadow", re.compile(r"drop-shadow", re.IGNORECASE)),
    ("linear-gradient", re.compile(r"linear-gradient", re.IGNORECASE)),
    ("radial-gradient", re.compile(r"radial-gradient", re.IGNORECASE)),
    ("backdrop-filter", re.compile(r"backdrop-filter", re.IGNORECASE)),
    ("backdrop-blur", re.compile(r"backdrop-blur", re.IGNORECASE)),
    ("chromium", re.compile(r"chromium", re.IGNORECASE)),
    ("banned-font", re.compile(r"\b(Inter|Roboto|Open Sans|Plus Jakarta Sans)\b")),
    ("nonzero-solid-border", re.compile(r"\b[1-9]\d*px\s+solid\b", re.IGNORECASE)),
]


def check_packages() -> None:
    pkg_file = ROOT / "iso-profile" / "packages.x86_64"
    pkgs = [
        line.strip()
        for line in pkg_file.read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.strip().startswith("#")
    ]
    dups = sorted({p for p in pkgs if pkgs.count(p) > 1})
    assert not dups, f"Duplicate packages in packages.x86_64: {dups}"
    missing = sorted(REQUIRED_PACKAGES - set(pkgs))
    assert not missing, f"Missing Phase 3D packages in packages.x86_64: {missing}"
    print(f"[verify-3d] packages.x86_64 OK ({len(pkgs)} total, all {len(REQUIRED_PACKAGES)} Phase 3D pkgs present, 0 duplicates)")


BORU_STORE_DIR = AIROOTFS / "usr" / "lib" / "boru-os" / "boru_store"
BORU_STORE_MODULES = [
    "__init__.py",
    "http_cache.py",
    "games.py",
    "catalog.py",
    "maintainer.py",
]


def check_python_compile_and_cli() -> None:
    for mod in BORU_STORE_MODULES:
        mp = BORU_STORE_DIR / mod
        assert mp.is_file(), f"Missing boru_store module: {mp}"
        py_compile.compile(str(mp), doraise=True)

    for exe in PYTHON_EXES:
        p = BIN_DIR / exe
        assert p.is_file(), f"Missing Phase 3D binary: {p}"
        py_compile.compile(str(p), doraise=True)
        for flag in ("--check", "--help"):
            proc = subprocess.run(
                [sys.executable, str(p), flag],
                capture_output=True,
                text=True,
                timeout=15,
                check=False,
            )
            assert proc.returncode == 0, f"{exe} {flag} failed ({proc.returncode}): {proc.stdout}\n{proc.stderr}"

    import json

    dry = subprocess.run(
        [sys.executable, str(BIN_DIR / "boru-store"), "maintain", "--dry-run", "--json"],
        capture_output=True,
        text=True,
        timeout=20,
        check=False,
    )
    assert dry.returncode == 0, f"boru-store maintain --dry-run --json failed: {dry.stderr}"
    payload = json.loads(dry.stdout)
    cfg = payload.get("config") or {}
    assert cfg.get("auto_maintain_enabled") is True, f"auto_maintain_enabled must default True: {cfg}"
    assert cfg.get("auto_repair_enabled") is True, f"auto_repair_enabled must default True: {cfg}"
    assert cfg.get("auto_update_enabled") is True, f"auto_update_enabled must default True: {cfg}"
    assert isinstance((payload.get("repair") or {}).get("checks"), list)
    print(f"[verify-3d] py_compile + --check + --help + maintain dry-run OK ({len(BORU_STORE_MODULES)} modules, {len(PYTHON_EXES)} executables)")


def check_desktop_entries() -> None:
    for fname, expected_name in DESKTOP_EXPECTED.items():
        fp = APPS_DIR / fname
        assert fp.is_file(), f"Missing .desktop file: {fp}"
        cp = configparser.ConfigParser(interpolation=None)
        cp.read(fp, encoding="utf-8")
        assert cp.has_section("Desktop Entry"), f"Invalid .desktop header in {fname}"
        assert cp.get("Desktop Entry", "Name") == expected_name, f"Wrong Name in {fname}: {cp.get('Desktop Entry', 'Name')}"
        assert cp.get("Desktop Entry", "Type") == "Application"
        exec_bin = cp.get("Desktop Entry", "Exec").split()[0]
        assert exec_bin == f"/usr/local/bin/{Path(fname).stem}", f"Unexpected Exec in {fname}: {exec_bin}"
        assert (BIN_DIR / Path(exec_bin).name).is_file(), f"Missing Exec target for {fname}: {exec_bin}"
        if shutil.which("desktop-file-validate"):
            proc = subprocess.run(["desktop-file-validate", str(fp)], capture_output=True, text=True, timeout=10, check=False)
            assert proc.returncode == 0, f"desktop-file-validate failed for {fname}: {proc.stdout} {proc.stderr}"
    print(f"[verify-3d] {len(DESKTOP_EXPECTED)} .desktop entries OK")


def check_integration() -> None:
    prof_path = ROOT / "iso-profile" / "profiledef.sh"
    prof_txt = prof_path.read_text(encoding="utf-8")
    for name in PYTHON_EXES:
        key = f'["/usr/local/bin/{name}"]="0:0:755"'
        assert key in prof_txt, f"Missing file_permissions entry in profiledef.sh: {key}"

    cust_path = AIROOTFS / "root" / "customize_airootfs.sh"
    cust_txt = cust_path.read_text(encoding="utf-8")
    for tok in (
        "python-requests",
        "/usr/lib/boru-os/boru_store/http_cache.py",
        "/usr/lib/boru-os/boru_store/games.py",
        "/usr/lib/boru-os/boru_store/catalog.py",
        "/usr/lib/boru-os/boru_store/maintainer.py",
        "/usr/local/bin/boru-store",
        "/usr/local/bin/boru-apps",
        "/usr/share/applications/boru-store.desktop",
        "/usr/share/applications/boru-apps.desktop",
    ):
        assert tok in cust_txt, f"Missing '{tok}' in customize_airootfs.sh"

    hypr_conf = (AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.conf").read_text(encoding="utf-8")
    hypr_lua = (AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.lua").read_text(encoding="utf-8")
    assert "boru-store daemon" in hypr_conf, "Missing 'boru-store daemon' in hyprland.conf"
    assert "boru-store daemon" in hypr_lua, "Missing 'boru-store daemon' in hyprland.lua"

    for bf in (prof_path, cust_path):
        proc = subprocess.run(["bash", "-n", str(bf)], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"bash -n failed on {bf}: {proc.stderr}"

    wf_txt = (ROOT / ".github" / "workflows" / "build-iso.yml").read_text(encoding="utf-8")
    assert "verify-phase3d.py" in wf_txt or "verify-all.py" in wf_txt, "Missing verify-phase3d.py/verify-all.py in .github/workflows/build-iso.yml"
    assert "python-requests" in wf_txt, "Missing python-requests in .github/workflows/build-iso.yml"

    print("[verify-3d] profiledef.sh, customize_airootfs.sh, hyprland daemon & build-iso.yml integration OK")


def check_anti_patterns() -> None:
    css_py = BORU_UI_DIR / "css.py"
    sys.path.insert(0, str(BORU_UI_DIR.parent))
    import boru_ui  # type: ignore

    light_css = boru_ui.build_gtk4_css("light")
    dark_css = boru_ui.build_gtk4_css("dark")
    for css in (light_css, dark_css):
        for tok in (
            "border: none;",
            ".boru-store-sidebar",
            ".boru-store-topbar",
            ".boru-store-viewport",
            ".boru-store-card",
            ".boru-store-pill",
            ".boru-proton-native",
            ".boru-proton-platinum",
            ".boru-proton-gold",
        ):
            assert tok in css, f"Missing expected CSS token: {tok}"
    assert "#F2E6D8" in light_css and "#2B3033" in dark_css

    for exe in PYTHON_EXES:
        code = (BIN_DIR / exe).read_text(encoding="utf-8")
        assert "BoruWindow" in code and "BoruApplication" in code, f"{exe} must use boru_ui BoruWindow and BoruApplication"

    scan_targets = [
        *[BORU_STORE_DIR / mod for mod in BORU_STORE_MODULES],
        *[BIN_DIR / name for name in PYTHON_EXES],
        *[APPS_DIR / name for name in DESKTOP_EXPECTED],
        css_py,
    ]
    violations: list[str] = []
    for path in scan_targets:
        text = path.read_text(encoding="utf-8", errors="replace")
        for label, rx in ANTI_PATTERN_REGEXES:
            for m in rx.finditer(text):
                line_no = text.count("\n", 0, m.start()) + 1
                violations.append(f"{path.relative_to(ROOT)}:{line_no} [{label}] -> {m.group(0)!r}")
    assert not violations, "Anti-pattern violations detected:\n  " + "\n  ".join(violations)
    print(f"[verify-3d] 0px borderless & anti-pattern scan OK ({len(scan_targets)} files, 0 violations)")


def main() -> int:
    check_packages()
    check_python_compile_and_cli()
    check_desktop_entries()
    check_integration()
    check_anti_patterns()
    print("[verify-3d] ALL PHASE 3D CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
