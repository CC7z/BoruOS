"""Headless pure-Python helpers for Boru OS applications (no gi dependency)."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any, Sequence


def ensure_boru_path(script_file: str | Path | None = None) -> None:
    """Ensure /usr/lib/boru-os and repo-relative ../lib/boru-os are importable."""
    candidates: list[Path] = [Path("/usr/lib/boru-os")]
    if script_file is not None:
        p = Path(script_file).resolve()
        candidates.insert(0, p.parent.parent / "lib" / "boru-os")
    for cand in reversed(candidates):
        s = str(cand)
        if cand.is_dir() and s not in sys.path:
            sys.path.insert(0, s)


def check_gtk4_available() -> tuple[bool, str]:
    """Verify PyGObject + GTK4 availability without terminating the caller."""
    try:
        import gi  # type: ignore

        gi.require_version("Gtk", "4.0")
        from gi.repository import Gtk  # type: ignore # noqa: F401

        return True, "GTK4 hazir"
    except Exception as exc:
        return False, f"GTK4 kullanilamiyor: {exc}"


def run_cmd(
    argv: Sequence[str],
    timeout: float = 12.0,
    input_text: str | None = None,
    env: dict[str, str] | None = None,
) -> tuple[int, str, str]:
    """Run subprocess safely and return (returncode, stdout, stderr)."""
    merged_env = None
    if env:
        merged_env = dict(os.environ)
        merged_env.update(env)
    try:
        proc = subprocess.run(
            list(argv),
            input=input_text,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=merged_env,
            check=False,
        )
        return int(proc.returncode), proc.stdout or "", proc.stderr or ""
    except FileNotFoundError:
        return 127, "", f"Komut bulunamadi: {argv[0]}"
    except subprocess.TimeoutExpired:
        return 124, "", f"Zaman asimi ({timeout}s): {' '.join(argv)}"
    except OSError as exc:
        return 1, "", str(exc)


def run_json_cmd(
    argv: Sequence[str],
    timeout: float = 12.0,
) -> Any | None:
    """Run a CLI command expected to emit JSON and parse it safely."""
    rc, out, _ = run_cmd(argv, timeout=timeout)
    if rc != 0 and not out.strip():
        return None
    text = out.strip()
    if not text:
        return None
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return None


def spawn_detached(argv: Sequence[str], cwd: str | None = None) -> tuple[bool, str]:
    """Spawn a GUI/CLI command detached from the parent process."""
    try:
        subprocess.Popen(
            list(argv),
            cwd=cwd,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            stdin=subprocess.DEVNULL,
            start_new_session=True,
        )
        return True, "Baslatildi"
    except OSError as exc:
        return False, str(exc)


def set_active_theme(mode: str) -> tuple[bool, str]:
    """Switch active Boru OS theme via boru-theme CLI."""
    clean = "dark" if str(mode).strip().lower() == "dark" else "light"
    theme_bin = shutil.which("boru-theme") or "/usr/local/bin/boru-theme"
    if Path(theme_bin).exists():
        rc, out, err = run_cmd([theme_bin, "set", clean], timeout=5.0)
        if rc == 0:
            return True, out.strip() or clean
        return False, err.strip() or f"boru-theme hata kodu: {rc}"
    return False, "boru-theme bulunamadi"


def refresh_quickshell_drop() -> None:
    """Notify Quickshell BörüDrop shelf if running under Wayland."""
    if not os.environ.get("WAYLAND_DISPLAY"):
        return
    qs = shutil.which("qs")
    if not qs:
        return
    shell_qml = Path("/etc/boru-os/quickshell/shell.qml")
    if shell_qml.is_file():
        spawn_detached([qs, "ipc", "-p", str(shell_qml), "call", "boru", "refreshDrop"])


def send_to_borudrop(
    paths: Sequence[str | Path] | None = None,
    text: str | None = None,
    source: str = "boru-ui",
) -> tuple[bool, str]:
    """Send file(s)/folder(s) or text/color snippet to BörüDrop shelf (boru-dropd)."""
    dropd = shutil.which("boru-dropd") or "/usr/local/bin/boru-dropd"
    if not Path(dropd).exists():
        return False, "boru-dropd kurulu degil"

    if paths:
        str_paths = [str(Path(p)) for p in paths]
        rc, out, err = run_cmd([dropd, "add-file", *str_paths, "--source", source], timeout=8.0)
        if rc == 0:
            refresh_quickshell_drop()
            return True, out.strip() or f"{len(str_paths)} oge BörüDrop rafina eklendi"
        return False, err.strip() or out.strip() or "BörüDrop ekleme basarisiz"

    if text is not None and text.strip():
        rc, out, err = run_cmd([dropd, "add-text", text, "--source", source], timeout=8.0)
        if rc == 0:
            refresh_quickshell_drop()
            return True, out.strip() or "Metin BörüDrop rafina eklendi"
        return False, err.strip() or out.strip() or "BörüDrop metin ekleme basarisiz"

    return False, "Eklenecek dosya veya metin belirtilmedi"


def copy_to_clipboard(text: str) -> bool:
    """Copy plain text to Wayland clipboard via wl-copy when available."""
    wl_copy = shutil.which("wl-copy")
    if not wl_copy:
        return False
    rc, _, _ = run_cmd([wl_copy], timeout=3.0, input_text=text)
    return rc == 0


def format_bytes(num_bytes: int | float | None) -> str:
    """Format byte counts cleanly for tabular monospace UI labels."""
    if num_bytes is None:
        return "0 B"
    val = float(num_bytes)
    if val < 0:
        return "0 B"
    units = ["B", "KB", "MB", "GB", "TB"]
    idx = 0
    while val >= 1024.0 and idx < len(units) - 1:
        val /= 1024.0
        idx += 1
    if idx == 0:
        return f"{int(val)} B"
    if val >= 100:
        return f"{val:.0f} {units[idx]}"
    return f"{val:.1f} {units[idx]}"


def format_rate(bytes_per_sec: float | None) -> str:
    """Format network throughput rate."""
    if bytes_per_sec is None or bytes_per_sec < 0:
        return "0 B/s"
    return f"{format_bytes(bytes_per_sec)}/s"
