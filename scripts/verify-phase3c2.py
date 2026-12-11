#!/usr/bin/env python3
"""verify-phase3c2.py - Local & CI verification for Boru OS Phase 3C-2 (7 apps + BörüKöprü PC/Android)."""

from __future__ import annotations

import configparser
import json
import py_compile
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AIROOTFS = ROOT / "iso-profile" / "airootfs"
BIN_DIR = AIROOTFS / "usr" / "local" / "bin"
APPS_DIR = AIROOTFS / "usr" / "share" / "applications"
ANDROID_DIR = ROOT / "android" / "boru-kopru-app"

REQUIRED_PACKAGES = {
    "wf-recorder",
    "ffmpeg",
    "zbar",
    "gtk4-layer-shell",
    "python-websockets",
    "python-aiohttp",
    "python-qrcode",
    "python-pillow",
    "python-evdev",
    "avahi",
    "nss-mdns",
    "openssh",
}

PYTHON_EXES = [
    "boru-kisa",
    "boru-kisad",
    "boru-golge",
    "boru-golged",
    "boru-yedek",
    "boru-serv",
    "boru-sozluk",
    "boru-qr",
    "boru-kalem",
    "boru-kopru",
    "boru-koprud",
    "boru-kopru-overlay",
]

DESKTOP_EXPECTED = {
    "boru-kisa.desktop": "BörüKısa",
    "boru-golge.desktop": "Gölge",
    "boru-yedek.desktop": "BörüYedek",
    "boru-serv.desktop": "BörüServ",
    "boru-sozluk.desktop": "BörüSözlük",
    "boru-qr.desktop": "BörüQR",
    "boru-kalem.desktop": "BörüKalem",
    "boru-kopru.desktop": "BörüKöprü",
}

ANDROID_REQUIRED_FILES = [
    "settings.gradle.kts",
    "build.gradle.kts",
    "gradle.properties",
    "gradle/wrapper/gradle-wrapper.properties",
    "app/build.gradle.kts",
    "app/proguard-rules.pro",
    "app/src/main/AndroidManifest.xml",
    "app/src/main/res/values/strings.xml",
    "app/src/main/res/values/colors.xml",
    "app/src/main/res/values/themes.xml",
    "app/src/main/res/xml/network_security_config.xml",
    "app/src/main/res/mipmap-anydpi-v26/ic_launcher.xml",
    "app/src/main/res/drawable/ic_launcher_background.xml",
    "app/src/main/res/drawable/ic_launcher_foreground.xml",
    "app/src/main/java/com/boruos/kopru/ThemePalette.kt",
    "app/src/main/java/com/boruos/kopru/KopruClient.kt",
    "app/src/main/java/com/boruos/kopru/StylusTouchpadView.kt",
    "app/src/main/java/com/boruos/kopru/GamepadGyroView.kt",
    "app/src/main/java/com/boruos/kopru/PortraitCaptureActivity.kt",
    "app/src/main/java/com/boruos/kopru/MainActivity.kt",
]

ANTI_PATTERN_REGEXES = [
    ("box-shadow", re.compile(r"box-shadow", re.IGNORECASE)),
    ("drop-shadow", re.compile(r"drop-shadow", re.IGNORECASE)),
    ("linear-gradient", re.compile(r"linear-gradient", re.IGNORECASE)),
    ("radial-gradient", re.compile(r"radial-gradient", re.IGNORECASE)),
    ("backdrop-filter", re.compile(r"backdrop-filter", re.IGNORECASE)),
    ("chromium", re.compile(r"chromium", re.IGNORECASE)),
    ("banned-font", re.compile(r"\b(Inter|Roboto|Open Sans|Plus Jakarta Sans)\b")),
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
    assert not missing, f"Missing Phase 3C-2 packages in packages.x86_64: {missing}"
    print(f"[verify-3c2] packages.x86_64 OK ({len(pkgs)} total, all 12 Phase 3C-2 pkgs present, 0 duplicates)")


def check_python_compile_and_cli() -> None:
    for exe in PYTHON_EXES:
        p = BIN_DIR / exe
        assert p.is_file(), f"Missing Phase 3C-2 binary: {p}"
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
    print(f"[verify-3c2] py_compile + --check + --help OK ({len(PYTHON_EXES)} Phase 3C-2 executables)")


def check_configs_and_scripts() -> None:
    dict_path = AIROOTFS / "usr" / "share" / "boru-os" / "sozluk" / "core-dict.json"
    assert dict_path.is_file(), f"Missing dictionary file: {dict_path}"
    dict_data = json.loads(dict_path.read_text(encoding="utf-8"))
    if isinstance(dict_data, dict):
        entries = dict_data.get("entries", dict_data)
        assert len(entries) >= 50, f"Unexpectedly small dictionary ({len(entries)} entries)"
    elif isinstance(dict_data, list):
        assert len(dict_data) >= 50, f"Unexpectedly small dictionary ({len(dict_data)} entries)"
    else:
        raise AssertionError("core-dict.json has invalid root JSON type")

    udev_rule = AIROOTFS / "etc" / "udev" / "rules.d" / "99-boru-uinput.rules"
    assert udev_rule.is_file() and "uinput" in udev_rule.read_text(encoding="utf-8"), "Invalid 99-boru-uinput.rules"

    mod_load = AIROOTFS / "etc" / "modules-load.d" / "boru-uinput.conf"
    assert mod_load.is_file() and "uinput" in mod_load.read_text(encoding="utf-8"), "Invalid boru-uinput.conf"

    hypr_conf = (AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.conf").read_text(encoding="utf-8")
    hypr_lua = (AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.lua").read_text(encoding="utf-8")
    for token in ("boru-sozluk --popup", "boru-golged save", "boru-kisad", "boru-koprud"):
        assert token in hypr_conf, f"Missing '{token}' in hyprland.conf"
        assert token in hypr_lua, f"Missing '{token}' in hyprland.lua"

    for bf in (AIROOTFS / "root" / "customize_airootfs.sh", ROOT / "iso-profile" / "profiledef.sh"):
        proc = subprocess.run(["bash", "-n", str(bf)], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"bash -n failed on {bf}: {proc.stderr}"

    if shutil.which("luac"):
        lua_path = AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.lua"
        proc = subprocess.run(["luac", "-p", str(lua_path)], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"luac -p failed: {proc.stderr}"

    print("[verify-3c2] udev, modules-load, core-dict.json, Hyprland binds/autostarts & bash/lua OK")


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
        assert exec_bin.startswith("/usr/local/bin/"), f"Unexpected Exec in {fname}: {exec_bin}"
        assert (BIN_DIR / Path(exec_bin).name).is_file(), f"Missing Exec target for {fname}: {exec_bin}"
        if shutil.which("desktop-file-validate"):
            proc = subprocess.run(["desktop-file-validate", str(fp)], capture_output=True, text=True, timeout=10, check=False)
            assert proc.returncode == 0, f"desktop-file-validate failed for {fname}: {proc.stdout} {proc.stderr}"
    print(f"[verify-3c2] {len(DESKTOP_EXPECTED)} .desktop entries OK")


def check_profiledef_permissions() -> None:
    prof_txt = (ROOT / "iso-profile" / "profiledef.sh").read_text(encoding="utf-8")
    for name in PYTHON_EXES:
        key = f'["/usr/local/bin/{name}"]="0:0:755"'
        assert key in prof_txt, f"Missing file_permissions entry in profiledef.sh: {key}"
    print("[verify-3c2] profiledef.sh Phase 3C-2 permissions parity OK")


def check_android_project() -> None:
    for rel in ANDROID_REQUIRED_FILES:
        fp = ANDROID_DIR / rel
        assert fp.is_file(), f"Missing Android file: {fp}"

    for xml_file in sorted(ANDROID_DIR.rglob("*.xml")):
        if "/build/" in str(xml_file):
            continue
        ET.parse(str(xml_file))

    palette_txt = (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/ThemePalette.kt").read_text(encoding="utf-8")
    for color_hex in ("#F2E6D8", "#FAF4EC", "#E8DAC9", "#2B3033", "#5C6368", "#6E6862", "#383E42", "#31373B", "#BDB3A7", "#9E968D", "#5E8B7E", "#D49B35", "#C84B31"):
        assert color_hex.lower() in palette_txt.lower(), f"Missing Boru palette color {color_hex} in ThemePalette.kt"
    assert "maxLines = 1" in palette_txt and "isAllCaps = false" in palette_txt, "ThemePalette.kt must enforce single-line non-all-caps buttons"

    for kt in sorted((ANDROID_DIR / "app/src/main/java").rglob("*.kt")):
        kt_txt = kt.read_text(encoding="utf-8")
        assert "setStroke(" not in kt_txt, f"Forbidden border stroke (setStroke) in {kt.relative_to(ROOT)}"

    manifest_txt = (ANDROID_DIR / "app/src/main/AndroidManifest.xml").read_text(encoding="utf-8")
    assert 'android:screenOrientation="portrait"' in manifest_txt, "MainActivity must lock screenOrientation=portrait"
    assert ".PortraitCaptureActivity" in manifest_txt, "Missing PortraitCaptureActivity in AndroidManifest.xml"

    stylus_txt = (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/StylusTouchpadView.kt").read_text(encoding="utf-8")
    assert "TOOL_TYPE_STYLUS" in stylus_txt, "StylusTouchpadView.kt must handle Samsung S Pen TOOL_TYPE_STYLUS"

    main_txt = (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/MainActivity.kt").read_text(encoding="utf-8")
    assert "setOrientationLocked(true)" in main_txt and "PortraitCaptureActivity::class.java" in main_txt, "MainActivity must launch portrait-locked QR scanner"

    gyro_txt = (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/GamepadGyroView.kt").read_text(encoding="utf-8")
    assert "TYPE_ROTATION_VECTOR" in gyro_txt and "onTabActivated" in gyro_txt and "calibrateCenter" in gyro_txt, "Missing gyro rotation sensor & auto-center calibration"

    strings_txt = (ANDROID_DIR / "app/src/main/res/values/strings.xml").read_text(encoding="utf-8")
    assert "BörüKöprü" in strings_txt, "strings.xml missing BörüKöprü app name"

    print(f"[verify-3c2] Android 0px borderless UI, portrait lock, S Pen, Gyro 0.00 calibration & palette OK ({len(ANDROID_REQUIRED_FILES)} files)")


def check_anti_patterns() -> None:
    android_sources = [
        p
        for ext in ("*.kt", "*.xml", "*.kts")
        for p in ANDROID_DIR.rglob(ext)
        if "/build/" not in str(p) and "/.gradle/" not in str(p)
    ]
    scan_targets = [
        *[BIN_DIR / name for name in PYTHON_EXES],
        *[APPS_DIR / name for name in DESKTOP_EXPECTED],
        AIROOTFS / "etc" / "udev" / "rules.d" / "99-boru-uinput.rules",
        AIROOTFS / "etc" / "modules-load.d" / "boru-uinput.conf",
        AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.conf",
        AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.lua",
        *sorted(android_sources),
    ]
    violations: list[str] = []
    for path in scan_targets:
        text = path.read_text(encoding="utf-8", errors="replace")
        for label, rx in ANTI_PATTERN_REGEXES:
            for m in rx.finditer(text):
                line_no = text.count("\n", 0, m.start()) + 1
                violations.append(f"{path.relative_to(ROOT)}:{line_no} [{label}] -> {m.group(0)!r}")
    assert not violations, "Anti-pattern violations detected:\n  " + "\n  ".join(violations)
    print(f"[verify-3c2] anti-pattern scan OK ({len(scan_targets)} files, 0 violations)")


def main() -> int:
    check_packages()
    check_python_compile_and_cli()
    check_configs_and_scripts()
    check_desktop_entries()
    check_profiledef_permissions()
    check_android_project()
    check_anti_patterns()
    print("[verify-3c2] ALL PHASE 3C-2 CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
