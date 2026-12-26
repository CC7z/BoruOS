"""Shared Boru OS GTK4 UI library (Kum Beji / RAL 7016, 20px titlebar lock)."""

from __future__ import annotations

from .css import build_gtk4_css
from .helpers import (
    check_gtk4_available,
    copy_to_clipboard,
    ensure_boru_path,
    format_bytes,
    format_rate,
    run_cmd,
    run_json_cmd,
    send_to_borudrop,
    set_active_theme,
    spawn_detached,
)
from .tokens import (
    PALETTES,
    RADII,
    SHEET_ALPHA,
    SHELL_ALPHA,
    SPACING,
    TYPOGRAPHY,
    WINDOW_CONTROLS,
    get_active_theme,
    get_palette,
    load_design_tokens,
    theme_file_path,
    theme_state_dir,
)

__version__ = "2.0.0"

__all__ = [
    "PALETTES",
    "RADII",
    "SHEET_ALPHA",
    "SHELL_ALPHA",
    "SPACING",
    "TYPOGRAPHY",
    "WINDOW_CONTROLS",
    "build_gtk4_css",
    "check_gtk4_available",
    "copy_to_clipboard",
    "ensure_boru_path",
    "format_bytes",
    "format_rate",
    "get_active_theme",
    "get_palette",
    "get_theme_manager",
    "get_window_classes",
    "load_design_tokens",
    "run_cmd",
    "run_json_cmd",
    "send_to_borudrop",
    "set_active_theme",
    "spawn_detached",
    "theme_file_path",
    "theme_state_dir",
]


def get_theme_manager():
    from .theme import ThemeManager

    return ThemeManager.get()


def get_window_classes():
    from .window import BoruApplication, BoruWindow

    return BoruApplication, BoruWindow
