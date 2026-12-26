#!/usr/bin/env python3
"""verify-phase4.py - Local & CI verification for Boru OS Phase 4 (v1.0)."""

from __future__ import annotations

import configparser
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
PAM_DIR = AIROOTFS / "etc" / "pam.d"
WAYFIRE_DIR = AIROOTFS / "etc" / "boru-os" / "wayfire"
QS_DIR = AIROOTFS / "etc" / "boru-os" / "quickshell"
ICONS_DIR = AIROOTFS / "usr" / "share" / "icons" / "BoruOS"
ANDROID_DIR = ROOT / "android" / "boru-kopru-app"

REQUIRED_PACKAGES = {
    "wayfire",
    "xdg-desktop-portal-wlr",
    "swayidle",
    "wlopm",
    "wlr-randr",
    "python-opencv",
    "v4l-utils",
    "parted",
    "dosfstools",
    "e2fsprogs",
    "btrfs-progs",
    "arch-install-scripts",
    "efibootmgr",
}

RUST_EXES = [
    "boru-ayar",
]

PYTHON_EXES = [
    "boru-face",
    "boru-face-auth",
    "boru-kur",
    "boru-hosgeldin",
    "boru-kopru",
    "boru-koprud",
]

DESKTOP_EXPECTED = {
    "boru-kur.desktop": ("BörüKur", "boru-kur"),
    "boru-hosgeldin.desktop": ("BörüHoşgeldin", "boru-hosgeldin"),
    "boru-kopru.desktop": ("BörüKöprü", "boru-kopru"),
    "boru-web.desktop": ("BörüWeb (Gecko)", "boru-web"),
}

REQUIRED_26_SVGS = [
    "boru-kurtgozu.svg",
    "boru-nabiz.svg",
    "boru-kesit.svg",
    "boru-archive.svg",
    "boru-case.svg",
    "boru-game.svg",
    "boru-sounds.svg",
    "boru-serv.svg",
    "boru-kopru.svg",
    "boru-files.svg",
    "boru-pad.svg",
    "boru-hesap.svg",
    "boru-terminal.svg",
    "boru-ayar.svg",
    "boru-kisa.svg",
    "boru-golge.svg",
    "boru-yedek.svg",
    "boru-sozluk.svg",
    "boru-qr.svg",
    "boru-store.svg",
    "boru-apps.svg",
    "boru-kalem.svg",
    "boru-web.svg",
    "boru-os.svg",
    "boru-kur.svg",
    "boru-hosgeldin.svg",
]

ALLOWED_SVG_COLORS = {
    "#2B3033",
    "#383E42",
    "#31373B",
    "#F2E6D8",
    "#FAF4EC",
    "#E8DAC9",
    "#C84B31",
    "#D49B35",
    "#5E8B7E",
}

ANTI_PATTERN_REGEXES = [
    ("box-shadow", re.compile(r"box-shadow", re.IGNORECASE)),
    ("drop-shadow", re.compile(r"drop-shadow", re.IGNORECASE)),
    ("feDropShadow", re.compile(r"feDropShadow", re.IGNORECASE)),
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
    assert not missing, f"Missing Phase 4 packages in packages.x86_64: {missing}"
    print(f"[verify-4] packages.x86_64 OK ({len(pkgs)} total, all {len(REQUIRED_PACKAGES)} Phase 4 pkgs present, 0 duplicates)")


def check_python_compile_and_cli() -> None:
    for exe in PYTHON_EXES:
        p = BIN_DIR / exe
        assert p.is_file(), f"Missing executable: {p}"
        py_compile.compile(str(p), doraise=True)
        for flag in ("--check", "--help"):
            proc = subprocess.run([sys.executable, str(p), flag], capture_output=True, text=True, timeout=15, check=False)
            assert proc.returncode == 0, f"{exe} {flag} failed ({proc.returncode}): {proc.stdout}\n{proc.stderr}"

    # Verify boru-kur --dry-run works safely without touching disks and enforces v2.0 hardening
    dry = subprocess.run(
        [sys.executable, str(BIN_DIR / "boru-kur"), "--dry-run", "--mode", "dual-boot", "--user", "kaan", "--json"],
        capture_output=True,
        text=True,
        timeout=15,
        check=False,
    )
    assert dry.returncode == 0 and '"subvolumes"' in dry.stdout, f"boru-kur --dry-run failed: {dry.stderr}"
    for hard_tok in ("%wheel ALL=(ALL:ALL) ALL", "wayfire.ini", "BoruOS v2.0"):
        assert hard_tok in dry.stdout, f"Missing v2.0 hardening token '{hard_tok}' in boru-kur --dry-run output"

    apps_dir = ROOT / "apps"
    for rexe in RUST_EXES:
        assert (apps_dir / rexe / "Cargo.toml").is_file(), f"Missing Rust crate: {rexe}"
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

    print(f"[verify-4] py_compile + --check + --help + boru-kur --dry-run OK ({len(PYTHON_EXES)} Python + {len(RUST_EXES)} Rust executables)")


def check_pam_and_lock() -> None:
    face_cfg = AIROOTFS / "etc" / "boru-os" / "face.json"
    assert face_cfg.is_file(), "Missing /etc/boru-os/face.json"

    assert not (PAM_DIR / "hyprlock").exists(), "Legacy /etc/pam.d/hyprlock must be removed"
    for pam_name in ("boru-lock", "greetd", "sudo", "polkit-1"):
        p = PAM_DIR / pam_name
        assert p.is_file(), f"Missing PAM config: {p}"
        txt = p.read_text(encoding="utf-8")
        assert "auth" in txt and "sufficient" in txt and "pam_exec.so" in txt and "/usr/local/bin/boru-face-auth" in txt, (
            f"Invalid BörüYüz PAM entry in {pam_name}"
        )

    lock_qml = QS_DIR / "BoruLock.qml"
    assert lock_qml.is_file(), "Missing BoruLock.qml"
    lock_txt = lock_qml.read_text(encoding="utf-8")
    for tok in ("WlSessionLock", "WlSessionLockSurface", "PamContext", '"boru-lock"', "Theme.sheetBg", "Theme.radiusSheet"):
        assert tok in lock_txt, f"Missing '{tok}' in BoruLock.qml"

    idle_conf = WAYFIRE_DIR / "idle.conf"
    assert idle_conf.is_file(), "Missing wayfire/idle.conf"
    idle_txt = idle_conf.read_text(encoding="utf-8")
    assert "boru-lock" in idle_txt and "wlopm" in idle_txt, "wayfire/idle.conf must reference boru-lock and wlopm"

    for script_name in ("boru-lock", "boru-idle"):
        sp = BIN_DIR / script_name
        assert sp.is_file(), f"Missing {sp}"
        proc = subprocess.run(["bash", str(sp), "--check"], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"{script_name} --check failed: {proc.stdout} {proc.stderr}"

    wf_ini = (WAYFIRE_DIR / "wayfire.ini").read_text(encoding="utf-8")
    for tok in ("boru-lock", "boru-idle", "boru-hosgeldin --if-first-boot"):
        assert tok in wf_ini, f"Missing '{tok}' wiring in wayfire.ini"

    # Assert zero Hyprland remnants
    banned_rx = re.compile(r"\b(hyprland|hyprctl|hypridle)\b", re.IGNORECASE)
    for p in sorted((ROOT / "iso-profile").rglob("*")):
        if not p.is_file() or "__pycache__" in p.parts or p.suffix in (".png", ".apk", ".ogg", ".pyc"):
            continue
        txt = p.read_text(encoding="utf-8", errors="ignore")
        m = banned_rx.search(txt)
        assert m is None, f"Legacy Hyprland reference '{m.group(0)}' found in {p.relative_to(ROOT)}"

    hl_rx = re.compile(r"\bhyprlock\b", re.IGNORECASE)
    strict_targets = [
        ROOT / "iso-profile" / "packages.x86_64",
        AIROOTFS / "root" / "customize_airootfs.sh",
        ROOT / ".github" / "workflows" / "build-iso.yml",
        *[p for p in sorted((AIROOTFS / "etc").rglob("*")) if p.is_file()],
    ]
    for p in strict_targets:
        txt = p.read_text(encoding="utf-8", errors="ignore")
        m = hl_rx.search(txt)
        assert m is None, f"Legacy hyprlock reference found in {p.relative_to(ROOT)}"

    print("[verify-4] BörüYüz PAM + Custom BörüKilit (WlSessionLock + swayidle) + Wayfire (0 Hyprland remnants) OK")


def check_borukopru_revision() -> None:
    # Monect / gamepad / gyro must be completely absent
    assert not (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/GamepadGyroView.kt").exists(), "GamepadGyroView.kt must be removed"
    assert (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/ClipboardSyncService.kt").is_file(), "Missing ClipboardSyncService.kt"

    kd_txt = (BIN_DIR / "boru-koprud").read_text(encoding="utf-8")
    assert "VirtualInputBridge" not in kd_txt and "map_steer_axis" not in kd_txt, "Gamepad uinput remnants in boru-koprud"
    assert "ClipboardLoopGuard" in kd_txt and "wl-paste" in kd_txt and "sha256" in kd_txt.lower()

    k_txt = (BIN_DIR / "boru-kopru").read_text(encoding="utf-8")
    assert "_build_ctrl_tab" not in k_txt and "auto_clip_sw" in k_txt

    main_kt = (ANDROID_DIR / "app/src/main/java/com/boruos/kopru/MainActivity.kt").read_text(encoding="utf-8")
    assert "GamepadGyroView" not in main_kt and "ClipboardSyncService" in main_kt and "btnAutoClipboardToggle" in main_kt

    manifest = (ANDROID_DIR / "app/src/main/AndroidManifest.xml").read_text(encoding="utf-8")
    assert "hardware.sensor.gyroscope" not in manifest and ".ClipboardSyncService" in manifest

    fg_xml = (ANDROID_DIR / "app/src/main/res/drawable/ic_launcher_foreground.xml").read_text(encoding="utf-8")
    assert "#C84B31" in fg_xml and "#5E8B7E" in fg_xml and "#F2E6D8" in fg_xml and "#2B3033" in fg_xml
    print("[verify-4] BörüKöprü v1.0 revision (Monect removed, SHA-256 auto-clipboard, new launcher icon) OK")


def check_quickshell_notifications() -> None:
    for qname in ("NotificationStore.qml", "NotificationPopup.qml", "components/NotificationDrawer.qml"):
        qp = QS_DIR / qname
        assert qp.is_file(), f"Missing Quickshell notification component: {qp}"
    qmldir_txt = (QS_DIR / "qmldir").read_text(encoding="utf-8")
    assert "NotificationStore" in qmldir_txt and "NotificationPopup" in qmldir_txt
    shell_txt = (QS_DIR / "shell.qml").read_text(encoding="utf-8")
    assert "NotificationPopup" in shell_txt
    top_txt = (QS_DIR / "TopBar.qml").read_text(encoding="utf-8")
    assert "NotificationDrawer" in top_txt and "NotificationStore" in top_txt

    for qml in sorted(QS_DIR.rglob("*.qml")):
        qtxt = qml.read_text(encoding="utf-8")
        bad = [m.strip() for m in re.findall(r"border\.width\s*:\s*([^\n]+)", qtxt) if m.strip() != "0"]
        assert not bad, f"Non-zero border.width in {qml.relative_to(ROOT)}: {bad}"
    print("[verify-4] Quickshell BörüBildirim (0px borderless) OK")


def check_svg_icons_and_desktops() -> None:
    idx_file = ICONS_DIR / "index.theme"
    assert idx_file.is_file(), f"Missing {idx_file}"
    assert "Name=BoruOS" in idx_file.read_text(encoding="utf-8")

    apps_svg_dir = ICONS_DIR / "scalable" / "apps"
    hex_rx = re.compile(r"#[0-9A-Fa-f]{6}\b")
    for svg_name in REQUIRED_26_SVGS:
        sp = apps_svg_dir / svg_name
        assert sp.is_file(), f"Missing BoruOS SVG icon: {sp}"
        ET.parse(str(sp))
        txt = sp.read_text(encoding="utf-8")
        assert 'viewBox="0 0 128 128"' in txt, f"SVG {svg_name} must have viewBox='0 0 128 128'"
        for hx in hex_rx.findall(txt):
            assert hx.upper() in ALLOWED_SVG_COLORS, f"Disallowed color {hx} in {svg_name}"

    for ver in ("gtk-3.0", "gtk-4.0"):
        ini = (AIROOTFS / "etc" / ver / "settings.ini").read_text(encoding="utf-8")
        assert "gtk-icon-theme-name=BoruOS" in ini, f"Missing gtk-icon-theme-name=BoruOS in {ver}/settings.ini"

    for df in sorted(APPS_DIR.glob("boru-*.desktop")):
        cp = configparser.ConfigParser(interpolation=None)
        cp.read(df, encoding="utf-8")
        icon_name = cp.get("Desktop Entry", "Icon", fallback="")
        assert (apps_svg_dir / f"{icon_name}.svg").is_file(), f".desktop {df.name} icon '{icon_name}' missing SVG"
        if shutil.which("desktop-file-validate"):
            proc = subprocess.run(["desktop-file-validate", str(df)], capture_output=True, text=True, timeout=10, check=False)
            assert proc.returncode == 0, f"desktop-file-validate failed for {df.name}: {proc.stdout} {proc.stderr}"

    for fname, (exp_name, exp_icon) in DESKTOP_EXPECTED.items():
        cp = configparser.ConfigParser(interpolation=None)
        cp.read(APPS_DIR / fname, encoding="utf-8")
        assert cp.get("Desktop Entry", "Name") == exp_name
        assert cp.get("Desktop Entry", "Icon") == exp_icon
    print(f"[verify-4] 26 BoruOS SVG icons, GTK BoruOS icon theme & all .desktop bindings OK")


def check_integration_and_release() -> None:
    rel_file = AIROOTFS / "etc" / "boru-os" / "release"
    assert rel_file.is_file() and "BoruOS v2.0" in rel_file.read_text(encoding="utf-8"), "Missing /etc/boru-os/release BoruOS v2.0"

    prof_txt = (ROOT / "iso-profile" / "profiledef.sh").read_text(encoding="utf-8")
    for name in ("boru-face", "boru-face-auth", "boru-kur", "boru-hosgeldin", "boru-lock", "boru-idle", "boru-wf-ipc"):
        key = f'["/usr/local/bin/{name}"]="0:0:755"'
        assert key in prof_txt, f"Missing permission in profiledef.sh: {key}"

    cust_txt = (AIROOTFS / "root" / "customize_airootfs.sh").read_text(encoding="utf-8")
    for tok in (
        "BoruOS v2.0",
        "/var/lib/boru-face",
        "/usr/share/icons/BoruOS",
        "/etc/pam.d/boru-lock",
        "/etc/boru-os/quickshell/BoruLock.qml",
        "/etc/boru-os/wayfire/wayfire.ini",
        "/usr/local/bin/boru-kur",
        "/usr/local/bin/boru-hosgeldin",
    ):
        assert tok in cust_txt, f"Missing '{tok}' in customize_airootfs.sh"

    for bf in (ROOT / "iso-profile" / "profiledef.sh", AIROOTFS / "root" / "customize_airootfs.sh", BIN_DIR / "boru-theme"):
        proc = subprocess.run(["bash", "-n", str(bf)], capture_output=True, text=True, timeout=10, check=False)
        assert proc.returncode == 0, f"bash -n failed on {bf}: {proc.stderr}"

    wf_txt = (ROOT / ".github" / "workflows" / "build-iso.yml").read_text(encoding="utf-8")
    for ci_tok in ("verify-all.py", "--require-rust-tests", "wayfire", "swayidle", "BORU_KEYSTORE_BASE64", "python-opencv"):
        assert ci_tok in wf_txt, f"Missing '{ci_tok}' in .github/workflows/build-iso.yml"
    print("[verify-4] BoruOS v2.0 release, profiledef.sh, customize_airootfs.sh & build-iso.yml OK")


def check_anti_patterns() -> None:
    scan_targets = [
        *[BIN_DIR / name for name in [*PYTHON_EXES, "boru-lock", "boru-idle"]],
        *sorted((ROOT / "apps" / "boru-ayar" / "src").glob("*.rs")),
        *sorted((ROOT / "apps" / "boru-ayar" / "c").glob("*.c")),
        *sorted((ROOT / "apps" / "boru-ayar" / "c").glob("*.h")),
        *[APPS_DIR / df.name for df in sorted(APPS_DIR.glob("boru-*.desktop"))],
        *[PAM_DIR / n for n in ("boru-lock", "greetd", "sudo", "polkit-1")],
        WAYFIRE_DIR / "wayfire.ini",
        WAYFIRE_DIR / "idle.conf",
        *[QS_DIR / q for q in ("BoruLock.qml", "WayfireBridge.qml", "NotificationStore.qml", "NotificationPopup.qml", "components/NotificationDrawer.qml", "TopBar.qml", "shell.qml")],
        *[ICONS_DIR / "scalable" / "apps" / s for s in REQUIRED_26_SVGS],
        ANDROID_DIR / "app/src/main/java/com/boruos/kopru/ClipboardSyncService.kt",
        ANDROID_DIR / "app/src/main/java/com/boruos/kopru/KopruClient.kt",
        ANDROID_DIR / "app/src/main/java/com/boruos/kopru/MainActivity.kt",
        ANDROID_DIR / "app/src/main/res/drawable/ic_launcher_foreground.xml",
    ]
    violations: list[str] = []
    for path in scan_targets:
        text = path.read_text(encoding="utf-8", errors="replace")
        for label, rx in ANTI_PATTERN_REGEXES:
            for m in rx.finditer(text):
                line_no = text.count("\n", 0, m.start()) + 1
                violations.append(f"{path.relative_to(ROOT)}:{line_no} [{label}] -> {m.group(0)!r}")
    assert not violations, "Anti-pattern violations detected:\n  " + "\n  ".join(violations)
    print(f"[verify-4] 0px borderless & anti-pattern scan OK ({len(scan_targets)} files, 0 violations)")


def main() -> int:
    check_packages()
    check_python_compile_and_cli()
    check_pam_and_lock()
    check_borukopru_revision()
    check_quickshell_notifications()
    check_svg_icons_and_desktops()
    check_integration_and_release()
    check_anti_patterns()
    print("[verify-4] ALL PHASE 4 (BoruOS v2.0) CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
