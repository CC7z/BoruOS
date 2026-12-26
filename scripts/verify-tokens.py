#!/usr/bin/env python3
"""verify-tokens.py - Single-source Börü OS v2.0 design token parity verifier."""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AIROOTFS = ROOT / "iso-profile" / "airootfs"
TOKENS_PATH = AIROOTFS / "etc" / "boru-os" / "theme" / "design-tokens.json"

CORE_COLOR_KEYS = (
    "canvas",
    "surface",
    "input",
    "textPrimary",
    "textSecondary",
    "accent",
    "accentContrast",
    "ok",
    "warn",
    "danger",
    "info",
)

FORBIDDEN_REGEXES = [
    ("box-shadow", re.compile(r"box-shadow", re.IGNORECASE)),
    ("drop-shadow", re.compile(r"drop-shadow", re.IGNORECASE)),
    ("linear-gradient", re.compile(r"linear-gradient", re.IGNORECASE)),
    ("radial-gradient", re.compile(r"radial-gradient", re.IGNORECASE)),
    ("backdrop-filter", re.compile(r"backdrop-filter", re.IGNORECASE)),
    ("backdrop-blur", re.compile(r"backdrop-blur", re.IGNORECASE)),
    ("nonzero-solid-border", re.compile(r"\b[1-9]\d*px\s+solid\b", re.IGNORECASE)),
    ("banned-font", re.compile(r"\b(Inter|Roboto|Open Sans|Plus Jakarta Sans)\b")),
]

QML_FORBIDDEN_REGEXES = [
    ("DropShadow", re.compile(r"\bDropShadow\b")),
    ("MultiEffect", re.compile(r"\bMultiEffect\b")),
    ("LinearGradient", re.compile(r"\bLinearGradient\b")),
    ("RadialGradient", re.compile(r"\bRadialGradient\b")),
    ("banned-font", re.compile(r"\b(Inter|Roboto|Open Sans|Plus Jakarta Sans)\b")),
]


def _assert_hexes(label: str, text: str, hexes: list[str]) -> None:
    low = text.lower()
    missing = [h for h in hexes if h.lower() not in low]
    assert not missing, f"[{label}] Missing hex color tokens: {missing}"


def _assert_tokens(label: str, text: str, tokens: list[str]) -> None:
    missing = [t for t in tokens if t not in text]
    assert not missing, f"[{label}] Missing required tokens: {missing}"


def _scan_forbidden(label: str, text: str, regexes: list[tuple[str, re.Pattern[str]]]) -> None:
    hits: list[str] = []
    for name, rx in regexes:
        for m in rx.finditer(text):
            line = text.count("\n", 0, m.start()) + 1
            hits.append(f"{label}:{line} [{name}] -> {m.group(0)!r}")
    assert not hits, "Forbidden design anti-patterns detected:\n  " + "\n  ".join(hits)


def _load_spec() -> dict:
    assert TOKENS_PATH.is_file(), f"Missing design tokens JSON: {TOKENS_PATH}"
    data = json.loads(TOKENS_PATH.read_text(encoding="utf-8"))
    assert data.get("version") == "2.0.0", f"Expected version 2.0.0, got {data.get('version')}"
    tr = data.get("translucency") or {}
    assert tr.get("shellAlpha") == 0.82, f"Unexpected shellAlpha: {tr}"
    assert tr.get("sheetAlpha") == 0.96, f"Unexpected sheetAlpha: {tr}"
    assert tr.get("compositorBlurPlanned") == "wayfire", f"Unexpected compositorBlurPlanned: {tr}"
    slider = (data.get("controls") or {}).get("slider") or {}
    assert slider == {"height": "12px", "radius": "9999px", "knobless": True}, f"Unexpected slider spec: {slider}"
    borders = data.get("borders") or {}
    assert borders.get("width") == "0px", f"Expected 0px borders, got {borders}"
    radii = borders.get("radius") or {}
    for k, exp in (("window", "20px"), ("sheet", "20px"), ("card", "16px"), ("row", "12px"), ("pill", "9999px")):
        assert radii.get(k) == exp, f"Unexpected radius[{k}]: {radii.get(k)} != {exp}"
    print("[verify-tokens] design-tokens.json v2.0.0 schema OK")
    return data


def _palette_hexes(data: dict) -> tuple[list[str], list[str], list[str]]:
    light_colors = data["themes"]["light"]["colors"]
    dark_colors = data["themes"]["dark"]["colors"]
    controls = data["windowDecoration"]["controls"]
    light_hex = [light_colors[k]["hex"] for k in CORE_COLOR_KEYS]
    dark_hex = [dark_colors[k]["hex"] for k in CORE_COLOR_KEYS]
    ctrl_hex = [controls["minimize"], controls["maximize"], controls["close"]]
    return light_hex, dark_hex, ctrl_hex


def verify_rust_ui(light_hex: list[str], dark_hex: list[str], ctrl_hex: list[str]) -> None:
    tokens_rs = (ROOT / "apps" / "boru-ui-rs" / "src" / "tokens.rs").read_text(encoding="utf-8")
    css_rs = (ROOT / "apps" / "boru-ui-rs" / "src" / "css.rs").read_text(encoding="utf-8")
    combined = tokens_rs + "\n" + css_rs
    _assert_hexes("boru-ui-rs", combined, light_hex + dark_hex + ctrl_hex)
    _assert_tokens(
        "boru-ui-rs",
        combined,
        ["0.82", "0.96", "IBM Plex Sans", "JetBrains Mono", "20px", "16px", "12px", "9999px", "min-height: 12px", "border: none"],
    )
    _scan_forbidden("apps/boru-ui-rs/src/tokens.rs", tokens_rs, FORBIDDEN_REGEXES)
    _scan_forbidden("apps/boru-ui-rs/src/css.rs", css_rs, FORBIDDEN_REGEXES)
    print("[verify-tokens] Rust boru-ui-rs parity OK")


def verify_python_ui(light_hex: list[str], dark_hex: list[str], ctrl_hex: list[str]) -> None:
    ui_dir = AIROOTFS / "usr" / "lib" / "boru-os" / "boru_ui"
    tokens_py = (ui_dir / "tokens.py").read_text(encoding="utf-8")
    css_py = (ui_dir / "css.py").read_text(encoding="utf-8")
    combined = tokens_py + "\n" + css_py
    _assert_hexes("boru_ui", combined, light_hex + dark_hex + ctrl_hex)
    _assert_tokens(
        "boru_ui",
        combined,
        ["0.82", "0.96", "IBM Plex Sans", "JetBrains Mono", "20px", "16px", "12px", "9999px", "min-height: 12px", ".boru-sheet", ".boru-sheet-solo"],
    )
    _scan_forbidden("boru_ui/tokens.py", tokens_py, FORBIDDEN_REGEXES)
    _scan_forbidden("boru_ui/css.py", css_py, FORBIDDEN_REGEXES)
    print("[verify-tokens] Python boru_ui parity OK")


def verify_system_css(light_hex: list[str], dark_hex: list[str], ctrl_hex: list[str]) -> None:
    theme_css = (AIROOTFS / "etc" / "boru-os" / "theme" / "boru-theme.css").read_text(encoding="utf-8")
    gtk3_css = (AIROOTFS / "etc" / "boru-os" / "theme" / "boru-gtk3.css").read_text(encoding="utf-8")
    _assert_hexes("boru-theme.css", theme_css, light_hex + dark_hex + ctrl_hex)
    _assert_tokens("boru-theme.css", theme_css, ["IBM Plex Sans", "JetBrains Mono", "0.82", "0.96", "20px", "16px", "12px", "9999px"])
    _scan_forbidden("boru-theme.css", theme_css, FORBIDDEN_REGEXES)

    _assert_hexes("boru-gtk3.css", gtk3_css, ["#F2E6D8", "#2B3033", "#E8DAC9", "#31373B", *ctrl_hex])
    _assert_tokens("boru-gtk3.css", gtk3_css, ["0.82", "0.96", "20px", "12px", "9999px"])
    _scan_forbidden("boru-gtk3.css", gtk3_css, FORBIDDEN_REGEXES)
    print("[verify-tokens] System CSS (boru-theme.css + boru-gtk3.css) parity OK")


def verify_gecko_css(ctrl_hex: list[str]) -> None:
    gecko_dir = AIROOTFS / "etc" / "boru-os" / "gecko-app" / "chrome"
    gecko_css = (gecko_dir / "userChrome.css").read_text(encoding="utf-8")
    palette_css = (gecko_dir / "boru-palette.css").read_text(encoding="utf-8")
    combined = gecko_css + "\n" + palette_css
    _assert_hexes("userChrome.css+boru-palette.css", combined, ["#F2E6D8", "#2B3033", "#E8DAC9", "#31373B", "#5C6368", "#BDB3A7", *ctrl_hex])
    _assert_tokens("userChrome.css+boru-palette.css", combined, ["0.82", "0.96", "20px", "14px", "IBM Plex Sans"])
    _scan_forbidden("userChrome.css", gecko_css, FORBIDDEN_REGEXES)
    _scan_forbidden("boru-palette.css", palette_css, FORBIDDEN_REGEXES)
    print("[verify-tokens] Gecko userChrome.css + boru-palette.css parity OK")


def verify_quickshell(light_hex: list[str], dark_hex: list[str], ctrl_hex: list[str]) -> None:
    qdir = AIROOTFS / "etc" / "boru-os" / "quickshell"
    theme_qml = (qdir / "Theme.qml").read_text(encoding="utf-8")
    _assert_hexes("Theme.qml", theme_qml, light_hex + dark_hex + ctrl_hex)
    _assert_tokens(
        "Theme.qml",
        theme_qml,
        [
            "0.82",
            "0.96",
            "radiusWindow: 20",
            "radiusSheet: 20",
            "radiusCard: 16",
            "radiusRow: 12",
            "radiusPill: 9999",
            "sliderHeight: 12",
            "titleBarHeight: 20",
            "ctrlSize: 14",
            "IBM Plex Sans",
            "JetBrains Mono",
        ],
    )

    slider_qml = (qdir / "components" / "FlatSlider.qml").read_text(encoding="utf-8")
    assert "height: 12" in slider_qml, "[FlatSlider.qml] Slider track must be height: 12"
    assert not re.search(r"\bid\s*:\s*(handle|knob)\b", slider_qml), "[FlatSlider.qml] Must be knobless (no handle/knob id)"

    for qml in sorted(qdir.rglob("*.qml")):
        qtxt = qml.read_text(encoding="utf-8")
        bad_borders = [m.strip() for m in re.findall(r"border\.width\s*:\s*([^\n]+)", qtxt) if m.strip() != "0"]
        assert not bad_borders, f"Non-zero border.width in {qml.relative_to(ROOT)}: {bad_borders}"
        _scan_forbidden(str(qml.relative_to(ROOT)), qtxt, QML_FORBIDDEN_REGEXES)
    print(f"[verify-tokens] Quickshell Theme.qml + FlatSlider.qml + {len(list(qdir.rglob('*.qml')))} QML files OK")


def verify_android(light_hex: list[str], dark_hex: list[str], ctrl_hex: list[str]) -> None:
    kt_path = ROOT / "android" / "boru-kopru-app" / "app" / "src" / "main" / "java" / "com" / "boruos" / "kopru" / "ThemePalette.kt"
    kt_txt = kt_path.read_text(encoding="utf-8")
    _assert_hexes("ThemePalette.kt", kt_txt, light_hex + dark_hex + ctrl_hex)
    _assert_tokens(
        "ThemePalette.kt",
        kt_txt,
        ["makeFloatingSheet", "pal.surface, 20", "radiusDp: Int = 16", "makeKnoblessProgressBar", "dp(ctx, 12)", "9999"],
    )
    assert "setStroke(" not in kt_txt, "[ThemePalette.kt] Forbidden setStroke( call"

    gradle_txt = (ROOT / "android" / "boru-kopru-app" / "app" / "build.gradle.kts").read_text(encoding="utf-8")
    _assert_tokens("app/build.gradle.kts", gradle_txt, ["versionCode = 3", 'versionName = "2.0"'])
    print("[verify-tokens] Android ThemePalette.kt + app/build.gradle.kts parity OK")


def main() -> int:
    data = _load_spec()
    light_hex, dark_hex, ctrl_hex = _palette_hexes(data)
    verify_rust_ui(light_hex, dark_hex, ctrl_hex)
    verify_python_ui(light_hex, dark_hex, ctrl_hex)
    verify_system_css(light_hex, dark_hex, ctrl_hex)
    verify_gecko_css(ctrl_hex)
    verify_quickshell(light_hex, dark_hex, ctrl_hex)
    verify_android(light_hex, dark_hex, ctrl_hex)
    print("[verify-tokens] ALL 6 SURFACES MATCH design-tokens.json v2.0.0 (0 DRIFT)!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
