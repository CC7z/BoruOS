#!/usr/bin/env python3
"""verify-phase3c1.py - Comprehensive local & CI verification for Boru OS Phase 3C-1."""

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
    "gtk4",
    "python-gobject",
    "python-cairo",
    "mpv",
    "7zip",  # Arch [extra] replacement providing p7zip
    "unrar",
    "unzip",
    "zip",
    "tar",
    "mangohud",
    "iproute2",
    "nftables",
    "nmap",
    "arp-scan",
    "bluez",
    "bluez-utils",
    "wireplumber",
    "pipewire-alsa",
    "gstreamer",
    "gst-plugins-base",
    "gst-plugins-good",
    "gst-plugins-bad",
    "gst-plugins-ugly",
    "gst-libav",
    "libheif",
    "libavif",
    "libjxl",
    "libraw",
    "vte4",
    "polkit",
    "cryptsetup",
    "python-psutil",
}

RUST_EXES = [
    "boru-files",
    "boru-kurtgozu",
    "boru-pad",
    "boru-hesap",
    "boru-terminal",
    "boru-archive",
    "boru-kesit",
    "boru-ayar",
]

PYTHON_EXES = [
    "boru-nabiz",
    "boru-netctl",
    "boru-case",
    "boru-game",
    "boru-sounds",
    "boru-lofi-daemon",
    "boru-lofi-gen",
]

DESKTOP_EXPECTED = {
    "boru-files.desktop": "Klasörler",
    "boru-kurtgozu.desktop": "KurtGözü",
    "boru-pad.desktop": "Pad",
    "boru-hesap.desktop": "Hesap",
    "boru-nabiz.desktop": "Sistem Nabız",
    "boru-kesit.desktop": "Kesit",
    "boru-terminal.desktop": "Terminal",
    "boru-archive.desktop": "Arşiv Yöneticisi",
    "boru-ayar.desktop": "Ayarlar",
    "boru-case.desktop": "BörüCase",
    "boru-game.desktop": "BörüGame",
    "boru-sounds.desktop": "BörüSounds",
}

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
    assert not missing, f"Missing required packages in packages.x86_64: {missing}"
    print(f"[verify] packages.x86_64 OK ({len(pkgs)} packages, 0 duplicates)")


def check_python_compile_and_cli() -> None:
    ui_files = sorted(BORU_UI_DIR.glob("*.py"))
    assert len(ui_files) == 7, f"Expected 7 boru_ui files, found {len(ui_files)}"
    for f in ui_files:
        py_compile.compile(str(f), doraise=True)

    for exe in PYTHON_EXES:
        p = BIN_DIR / exe
        assert p.is_file(), f"Missing binary: {p}"
        py_compile.compile(str(p), doraise=True)
        for flag in ("--check", "--help"):
            proc = subprocess.run([sys.executable, str(p), flag], capture_output=True, text=True, timeout=15, check=False)
            assert proc.returncode == 0, f"{exe} {flag} failed ({proc.returncode}): {proc.stderr}"

    # Verify Rust workspace & native boru-files
    apps_dir = ROOT / "apps"
    for req in (
        apps_dir / "Cargo.toml",
        apps_dir / "boru-ui-rs" / "Cargo.toml",
        apps_dir / "boru-files" / "Cargo.toml",
        apps_dir / "boru-kurtgozu" / "Cargo.toml",
        apps_dir / "boru-pad" / "Cargo.toml",
        apps_dir / "boru-hesap" / "Cargo.toml",
        apps_dir / "boru-terminal" / "Cargo.toml",
        apps_dir / "boru-archive" / "Cargo.toml",
        apps_dir / "boru-kesit" / "Cargo.toml",
        apps_dir / "boru-ayar" / "Cargo.toml",
    ):
        assert req.is_file(), f"Missing Rust workspace file: {req}"

    if shutil.which("cargo") and shutil.which("pkg-config"):
        pc = subprocess.run(["pkg-config", "--exists", "gtk4"], capture_output=True, check=False)
        if pc.returncode == 0:
            ctest = subprocess.run(
                ["cargo", "test", "--manifest-path", str(apps_dir / "Cargo.toml")],
                capture_output=True,
                text=True,
                timeout=300,
                check=False,
            )
            assert ctest.returncode == 0, f"cargo test failed:\n{ctest.stdout}\n{ctest.stderr}"

    for rexe in RUST_EXES:
        candidates = [
            apps_dir / "target" / "release" / rexe,
            apps_dir / "target" / "debug" / rexe,
            BIN_DIR / rexe,
        ]
        found = next((c for c in candidates if c.is_file()), None)
        if found is not None:
            for flag in ("--check", "--help"):
                proc = subprocess.run([str(found), flag], capture_output=True, text=True, timeout=15, check=False)
                assert proc.returncode == 0, f"{found} {flag} failed ({proc.returncode}): {proc.stderr}"
    print(f"[verify] py_compile + --check + --help + Rust workspace OK ({len(ui_files)} UI modules, {len(PYTHON_EXES)} Python CLIs, {len(RUST_EXES)} Rust CLIs)")


def check_bash_and_lua() -> None:
    bash_files = [
        BIN_DIR / "boru",
        BIN_DIR / "boru-session",
        AIROOTFS / "etc" / "profile.d" / "boru-win-shell.sh",
        AIROOTFS / "root" / "customize_airootfs.sh",
        ROOT / "iso-profile" / "profiledef.sh",
    ]
    for bf in bash_files:
        assert bf.is_file(), f"Missing script: {bf}"
        proc = subprocess.run(["bash", "-n", str(bf)], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"bash -n failed on {bf}: {proc.stderr}"

    for flag in ("--check", "--help"):
        proc = subprocess.run(["bash", str(BIN_DIR / "boru"), flag], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"boru {flag} failed: {proc.stderr}"

    if shutil.which("luac"):
        lua_cfg = AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.lua"
        proc = subprocess.run(["luac", "-p", str(lua_cfg)], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"luac -p failed: {proc.stderr}"
    print("[verify] bash -n (+ boru wrapper) OK")


def check_boru_ui_tokens_and_css() -> None:
    sys.path.insert(0, str(BORU_UI_DIR.parent))
    import boru_ui  # type: ignore

    light_css = boru_ui.build_gtk4_css("light")
    dark_css = boru_ui.build_gtk4_css("dark")
    for tok in (
        "#F2E6D8", "#FAF4EC", "#E8DAC9", "#2B3033", "#5C6368", "#5E8B7E", "#D49B35", "#C84B31",
        "IBM Plex Sans", "JetBrains Mono", "min-height: 20px", "min-width: 14px", "min-height: 14px",
        "border: none;", "border-radius: 10px;", "border-radius: 20px;", "border-radius: 16px;",
        "border-radius: 9999px;", "min-height: 12px;", ".boru-sheet",
    ):
        assert tok in light_css, f"Missing light CSS token {tok}"
    for tok in (
        "#2B3033", "#383E42", "#31373B", "#F2E6D8", "#BDB3A7", "#5E8B7E", "#D49B35", "#C84B31",
        "IBM Plex Sans", "JetBrains Mono", "border: none;", "border-radius: 10px;",
        "border-radius: 20px;", "border-radius: 16px;", "border-radius: 9999px;",
        "min-height: 12px;", ".boru-sheet",
    ):
        assert tok in dark_css, f"Missing dark CSS token {tok}"
    for invalid in ("var(--", "display: flex", "box-sizing", "1px solid", "2px solid"):
        assert invalid not in light_css and invalid not in dark_css, f"Invalid/forbidden GTK4 CSS construct: {invalid}"

    # Verify Hyprland 0.57 compatibility (no misc.vfr) and 0px border_size
    for hname in ("hyprland.lua", "hyprland.conf"):
        htxt = (AIROOTFS / "etc" / "boru-os" / "hypr" / hname).read_text(encoding="utf-8")
        assert re.search(r"^\s*vfr\s*=", htxt, re.MULTILINE) is None, f"Forbidden legacy misc.vfr in {hname}"
        assert re.search(r"^\s*border_size\s*=\s*0\b", htxt, re.MULTILINE), f"border_size must be 0 in {hname}"

    # Verify Quickshell import "." and 0px borders across all QML files
    qdir = AIROOTFS / "etc" / "boru-os" / "quickshell"
    shell_qml = (qdir / "shell.qml").read_text(encoding="utf-8")
    assert 'import "."' in shell_qml, 'Missing import "." in quickshell/shell.qml'
    for qml in sorted(qdir.rglob("*.qml")):
        qtxt = qml.read_text(encoding="utf-8")
        bad = [m.strip() for m in re.findall(r"border\.width\s*:\s*([^\n]+)", qtxt) if m.strip() != "0"]
        assert not bad, f"Non-zero border.width in {qml.relative_to(ROOT)}: {bad}"

    # Verify greetd drop-in, tty1 mask, and clean /etc/issue
    greetd_dropin = (AIROOTFS / "etc" / "systemd" / "system" / "greetd.service.d" / "10-boru-plymouth.conf").read_text(encoding="utf-8")
    assert "Conflicts=getty@tty1.service" in greetd_dropin, "Missing Conflicts=getty@tty1.service in greetd drop-in"
    assert "systemd-user-sessions.service" in greetd_dropin and "plymouth-quit-wait.service" in greetd_dropin, "Missing After= ordering in greetd drop-in"
    issue_txt = (AIROOTFS / "etc" / "issue").read_text(encoding="utf-8")
    assert "Börü OS" in issue_txt and "Arch Linux" not in issue_txt and "archiso" not in issue_txt.lower(), "Invalid /etc/issue content"
    cust_txt = (AIROOTFS / "root" / "customize_airootfs.sh").read_text(encoding="utf-8")
    assert "systemctl mask getty@tty1.service" in cust_txt, "Missing getty@tty1.service mask in customize_airootfs.sh"

    print("[verify] boru_ui v2.0 GTK4 CSS, Hyprland 0.57, Quickshell & greetd/tty1 lock OK")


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
        bin_name = Path(exec_bin).name
        if bin_name in RUST_EXES:
            assert (BIN_DIR / bin_name).is_file() or (ROOT / "apps" / bin_name / "Cargo.toml").is_file(), (
                f"Missing Exec target or Rust crate for {fname}: {exec_bin}"
            )
        else:
            assert (BIN_DIR / bin_name).is_file(), f"Missing Exec target for {fname}: {exec_bin}"
        if shutil.which("desktop-file-validate"):
            proc = subprocess.run(["desktop-file-validate", str(fp)], capture_output=True, text=True, timeout=10, check=False)
            assert proc.returncode == 0, f"desktop-file-validate failed for {fname}: {proc.stdout} {proc.stderr}"
    print(f"[verify] {len(DESKTOP_EXPECTED)} .desktop entries OK")


def check_profiledef_permissions() -> None:
    prof_txt = (ROOT / "iso-profile" / "profiledef.sh").read_text(encoding="utf-8")
    for p in sorted(BIN_DIR.iterdir()):
        if p.is_file():
            key = f'["/usr/local/bin/{p.name}"]="0:0:755"'
            assert key in prof_txt, f"Missing file_permissions entry in profiledef.sh: {key}"
    for rexe in RUST_EXES:
        key = f'["/usr/local/bin/{rexe}"]="0:0:755"'
        assert key in prof_txt, f"Missing Rust exe file_permissions entry in profiledef.sh: {key}"
    print("[verify] profiledef.sh permissions parity OK")


def check_anti_patterns() -> None:
    rs_targets = [
        *sorted((ROOT / "apps" / "boru-ui-rs" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-files" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-kurtgozu" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-pad" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-hesap" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-terminal" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-terminal" / "c").glob("*.c")),
        *sorted((ROOT / "apps" / "boru-archive" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-kesit" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-ayar" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-ayar" / "c").glob("*.c")),
        *sorted((ROOT / "apps" / "boru-ayar" / "c").glob("*.h")),
    ]
    scan_targets = [
        *sorted(BORU_UI_DIR.glob("*.py")),
        *rs_targets,
        *[BIN_DIR / name for name in [*PYTHON_EXES, "boru", "boru-session"]],
        *[APPS_DIR / name for name in DESKTOP_EXPECTED],
        AIROOTFS / "etc" / "boru-os" / "mangohud" / "MangoHud.conf",
        AIROOTFS / "etc" / "profile.d" / "boru-win-shell.sh",
        AIROOTFS / "usr" / "share" / "polkit-1" / "actions" / "org.boruos.netctl.policy",
        AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.conf",
        AIROOTFS / "etc" / "boru-os" / "hypr" / "hyprland.lua",
    ]
    violations: list[str] = []
    for path in scan_targets:
        text = path.read_text(encoding="utf-8", errors="replace")
        for label, rx in ANTI_PATTERN_REGEXES:
            for m in rx.finditer(text):
                line_no = text.count("\n", 0, m.start()) + 1
                violations.append(f"{path.relative_to(ROOT)}:{line_no} [{label}] -> {m.group(0)!r}")
    assert not violations, "Anti-pattern violations detected:\n  " + "\n  ".join(violations)
    print(f"[verify] anti-pattern scan OK ({len(scan_targets)} files, 0 violations)")


def main() -> int:
    check_packages()
    check_python_compile_and_cli()
    check_bash_and_lua()
    check_boru_ui_tokens_and_css()
    check_desktop_entries()
    check_profiledef_permissions()
    check_anti_patterns()
    print("[verify] ALL PHASE 3C-1 CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
