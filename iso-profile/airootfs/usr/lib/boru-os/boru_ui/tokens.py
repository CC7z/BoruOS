"""Boru OS design tokens and live theme path/state helpers."""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any

DEFAULT_TOKENS_PATH = Path("/etc/boru-os/theme/design-tokens.json")
DEFAULT_THEME_FILE = Path("/etc/boru-os/theme/default-theme")

PALETTES: dict[str, dict[str, str]] = {
    "light": {
        "name": "Kum Beji",
        "color_scheme": "light",
        "canvas": "#F2E6D8",
        "surface": "#FAF4EC",
        "input": "#E8DAC9",
        "border": "#E8DAC9",
        "surface_subtle": "#E8DAC9",
        "surface_hover": "#DFCEBA",
        "text": "#2B3033",
        "muted": "#5C6368",
        "accent": "#2B3033",
        "accent_contrast": "#FAF4EC",
        "ok": "#2E5E4E",
        "warn": "#8C5A2B",
        "danger": "#8F342E",
        "info": "#35536B",
        "selection_bg": "#2B3033",
        "selection_fg": "#FAF4EC",
    },
    "dark": {
        "name": "RAL 7016",
        "color_scheme": "dark",
        "canvas": "#2B3033",
        "surface": "#383E42",
        "input": "#31373B",
        "border": "#31373B",
        "surface_subtle": "#31373B",
        "surface_hover": "#434A4F",
        "text": "#F2E6D8",
        "muted": "#BDB3A7",
        "accent": "#F2E6D8",
        "accent_contrast": "#2B3033",
        "ok": "#7FB39E",
        "warn": "#D9A76A",
        "danger": "#D97A73",
        "info": "#88AEC7",
        "selection_bg": "#F2E6D8",
        "selection_fg": "#2B3033",
    },
}

WINDOW_CONTROLS: dict[str, Any] = {
    "titlebar_height": 20,
    "control_size": 14,
    "control_radius": 9999,
    "position": "top-right",
    "minimize": "#5E8B7E",
    "maximize": "#D49B35",
    "close": "#C84B31",
    "glyph": "#FAF4EC",
}

TYPOGRAPHY: dict[str, str] = {
    "sans": "IBM Plex Sans",
    "mono": "JetBrains Mono",
    "sans_stack": "'IBM Plex Sans', 'Liberation Sans', 'DejaVu Sans', sans-serif",
    "mono_stack": "'JetBrains Mono', 'IBM Plex Mono', 'DejaVu Sans Mono', monospace",
}

SHELL_ALPHA: float = 0.82
SHEET_ALPHA: float = 0.96

RADII: dict[str, int] = {
    "none": 0,
    "xs": 6,
    "sm": 8,
    "md": 10,
    "row": 12,
    "card": 16,
    "sheet": 20,
    "window": 20,
    "pill": 9999,
}

SPACING: dict[str, int] = {
    "tight": 4,
    "related": 10,
    "group": 20,
    "section": 36,
    "viewport": 28,
}


def _hex_to_rgba(hex_color: str, alpha: float) -> str:
    h = hex_color.strip().lstrip("#")
    if len(h) == 6:
        try:
            r, g, b = int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)
            return f"rgba({r}, {g}, {b}, {alpha:.2f})"
        except ValueError:
            pass
    return hex_color


def load_design_tokens(tokens_path: Path | None = None) -> dict[str, Any]:
    """Load /etc/boru-os/theme/design-tokens.json when available."""
    path = tokens_path or DEFAULT_TOKENS_PATH
    if path.is_file():
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                return data
        except (OSError, json.JSONDecodeError):
            pass
    return {}


def get_palette(mode: str = "light", tokens_path: Path | None = None) -> dict[str, str]:
    """Return concrete hex color palette for 'light' (Kum Beji) or 'dark' (RAL 7016)."""
    clean_mode = "dark" if str(mode).strip().lower() == "dark" else "light"
    palette = dict(PALETTES[clean_mode])
    tokens = load_design_tokens(tokens_path)
    colors = (
        tokens.get("themes", {})
        .get(clean_mode, {})
        .get("colors", {})
    )
    if isinstance(colors, dict):
        mapping = {
            "canvas": "canvas",
            "surface": "surface",
            "input": "input",
            "border": "border",
            "surfaceSubtle": "surface_subtle",
            "textPrimary": "text",
            "textSecondary": "muted",
            "accent": "accent",
            "accentContrast": "accent_contrast",
            "ok": "ok",
            "warn": "warn",
            "danger": "danger",
            "info": "info",
        }
        for token_key, pal_key in mapping.items():
            entry = colors.get(token_key)
            if isinstance(entry, dict) and isinstance(entry.get("hex"), str):
                palette[pal_key] = entry["hex"]
    palette["shell_rgba"] = _hex_to_rgba(palette["canvas"], SHELL_ALPHA)
    palette["sheet_rgba"] = _hex_to_rgba(palette["surface"], SHEET_ALPHA)
    return palette


def theme_state_dir() -> Path:
    cfg_home = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config"))
    return cfg_home / "boru-os"


def theme_file_path() -> Path:
    return theme_state_dir() / "theme"


def get_active_theme() -> str:
    """Read active Boru OS theme ('light' or 'dark') from user/system config."""
    candidates = [theme_file_path(), DEFAULT_THEME_FILE]
    for path in candidates:
        try:
            if path.is_file():
                raw = path.read_text(encoding="utf-8").strip().lower()
                if raw in ("light", "dark"):
                    return raw
        except OSError:
            continue
    return "light"
