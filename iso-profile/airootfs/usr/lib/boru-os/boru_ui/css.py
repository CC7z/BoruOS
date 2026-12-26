"""Valid GTK4 CSS stylesheet generator for Boru OS v2.0 applications.

Oxygen Labs-inspired translucent shell (82%) + floating rounded content sheet (96%, 20px) +
connected active sidebar tab, strictly preserving Kum Beji / RAL 7016 matte palettes,
0px borderless separation, 16px cards, 12px rows/inputs, 9999px flat matte capsule controls,
12px knobless bar sliders, IBM Plex Sans & JetBrains Mono typography, and 20px titlebar lock.
"""

from __future__ import annotations

from .tokens import TYPOGRAPHY, WINDOW_CONTROLS, get_palette


def _hex_to_rgba(hex_color: str, alpha: float) -> str:
    h = hex_color.strip().lstrip("#")
    if len(h) == 6:
        try:
            r = int(h[0:2], 16)
            g = int(h[2:4], 16)
            b = int(h[4:6], 16)
            return f"rgba({r}, {g}, {b}, {alpha:.2f})"
        except ValueError:
            pass
    return hex_color


def build_gtk4_css(mode: str = "light") -> str:
    """Build valid concrete-color GTK4 CSS for Kum Beji (light) or RAL 7016 (dark) v2.0."""
    p = get_palette(mode)
    wc = WINDOW_CONTROLS
    font_sans = TYPOGRAPHY["sans"]
    font_mono = TYPOGRAPHY["mono"]
    tb_h = wc["titlebar_height"]
    ctrl_sz = wc["control_size"]
    shell_bg = _hex_to_rgba(p["canvas"], 0.82)
    sheet_bg = _hex_to_rgba(p["surface"], 0.96)

    return f"""/* Boru OS GTK4 Stylesheet v2.0 ({p['name']}) - 0px Borderless Matte Translucent Shell */

window.boru-window,
window.boru-window.background {{
  background-color: {shell_bg};
  background-image: none;
  color: {p['text']};
  font-family: "{font_sans}", "Liberation Sans", "DejaVu Sans", sans-serif;
  font-size: 13px;
  border: none;
  border-radius: 20px;
}}

.boru-canvas {{
  background-color: transparent;
  background-image: none;
  color: {p['text']};
}}

.boru-palette-anchor {{
  color: {p['canvas']};
  background-color: {p['surface']};
}}

.boru-titlebar {{
  min-height: {tb_h}px;
  background-color: transparent;
  background-image: none;
  color: {p['text']};
  border: none;
  padding: 0 10px;
}}

.boru-titlebar-title {{
  font-family: "{font_sans}", sans-serif;
  font-size: 11px;
  font-weight: 700;
  color: {p['text']};
  letter-spacing: 0.02em;
}}

.boru-titlebar-subtitle {{
  font-family: "{font_mono}", monospace;
  font-size: 10px;
  font-weight: 500;
  color: {p['muted']};
}}

button.boru-win-ctrl {{
  min-width: {ctrl_sz}px;
  min-height: {ctrl_sz}px;
  padding: 0;
  margin: 2px 3px;
  border-radius: 9999px;
  border: none;
  background-image: none;
  color: transparent;
  font-family: "{font_mono}", monospace;
  font-size: 10px;
  font-weight: 700;
  transition: all 160ms cubic-bezier(0.34, 1.32, 0.64, 1.0);
}}

button.boru-win-ctrl:hover,
button.boru-win-ctrl.is-hovered {{
  color: {wc['glyph']};
}}

button.boru-win-ctrl-min {{
  background-color: {wc['minimize']};
}}

button.boru-win-ctrl-max {{
  background-color: {wc['maximize']};
}}

button.boru-win-ctrl-close {{
  background-color: {wc['close']};
}}

.boru-sheet {{
  background-color: {sheet_bg};
  background-image: none;
  border: none;
  border-radius: 20px;
  margin: 2px 10px 10px 0px;
}}

.boru-sheet-solo {{
  background-color: {sheet_bg};
  background-image: none;
  border: none;
  border-radius: 20px;
  margin: 2px 10px 10px 10px;
}}

.boru-toolbar {{
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 8px 14px;
}}

.boru-statusbar {{
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 4px 14px;
  color: {p['muted']};
  font-size: 11px;
}}

.boru-sidebar {{
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 10px 0px 10px 10px;
}}

.boru-card {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 16px;
}}

.boru-card-tight {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 12px 14px;
}}

.boru-sheet .boru-card,
.boru-sheet .boru-card-tight,
.boru-sheet-solo .boru-card,
.boru-sheet-solo .boru-card-tight {{
  background-color: {p['canvas']};
  border: none;
  border-radius: 16px;
}}

.boru-row {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 8px 12px;
  transition: background-color 90ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
}}

.boru-sheet .boru-row,
.boru-sheet-solo .boru-row {{
  background-color: {p['canvas']};
}}

.boru-row:hover {{
  background-color: {p['surface_hover']};
}}

.boru-divider {{
  background-color: transparent;
  border: none;
  min-height: 8px;
  min-width: 8px;
}}

.boru-display {{
  font-family: "{font_sans}", sans-serif;
  font-size: 24px;
  font-weight: 700;
  color: {p['text']};
}}

.boru-heading {{
  font-family: "{font_sans}", sans-serif;
  font-size: 16px;
  font-weight: 700;
  color: {p['text']};
}}

.boru-section-label {{
  font-family: "{font_sans}", sans-serif;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.08em;
  color: {p['muted']};
}}

.boru-metric {{
  font-family: "{font_mono}", monospace;
  font-size: 20px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  color: {p['text']};
}}

.boru-mono {{
  font-family: "{font_mono}", monospace;
  font-variant-numeric: tabular-nums;
}}

.boru-muted {{
  color: {p['muted']};
}}

.boru-caption {{
  font-size: 11px;
  font-weight: 500;
  color: {p['muted']};
}}

.boru-ok-text {{
  color: {p['ok']};
}}

.boru-warn-text {{
  color: {p['warn']};
}}

.boru-danger-text {{
  color: {p['danger']};
}}

.boru-info-text {{
  color: {p['info']};
}}

button.boru-btn,
button {{
  min-height: 30px;
  padding: 5px 14px;
  background-color: {p['input']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 9999px;
  font-family: "{font_sans}", sans-serif;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-btn:hover,
button:hover {{
  background-color: {p['surface_hover']};
}}

button.boru-btn:disabled,
button:disabled {{
  opacity: 0.5;
}}

button.boru-btn-primary {{
  background-color: {p['accent']};
  background-image: none;
  color: {p['accent_contrast']};
  border: none;
}}

button.boru-btn-primary:hover {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  opacity: 0.92;
}}

button.boru-btn-ok {{
  background-color: {p['input']};
  color: {p['ok']};
  border: none;
}}

button.boru-btn-warn {{
  background-color: {p['input']};
  color: {p['warn']};
  border: none;
}}

button.boru-btn-danger {{
  background-color: {p['input']};
  color: {p['danger']};
  border: none;
}}

button.boru-btn-danger:hover {{
  background-color: {p['danger']};
  color: {p['accent_contrast']};
}}

button.boru-btn-flat {{
  background-color: transparent;
  background-image: none;
  border: none;
}}

button.boru-btn-flat:hover {{
  background-color: {p['input']};
}}

button.boru-tab {{
  min-height: 28px;
  padding: 4px 14px;
  background-color: transparent;
  background-image: none;
  color: {p['muted']};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-tab:hover {{
  background-color: {p['input']};
  color: {p['text']};
}}

button.boru-tab-active {{
  background-color: {p['accent']};
  background-image: none;
  color: {p['accent_contrast']};
  border: none;
}}

/* Connected Active Sidebar Tab (Oxygen Labs Photo 2 geometry) */
button.boru-nav-item {{
  min-height: 36px;
  padding: 6px 14px;
  margin-right: 10px;
  background-color: transparent;
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 9999px;
  font-size: 13px;
  font-weight: 500;
  transition: background-color 160ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-nav-item:hover {{
  background-color: {p['input']};
}}

button.boru-nav-item-active {{
  margin-right: 0px;
  padding-right: 24px;
  background-color: {sheet_bg};
  color: {p['text']};
  border: none;
  border-radius: 9999px 0px 0px 9999px;
  font-weight: 700;
}}

button.boru-nav-item-active:hover {{
  background-color: {sheet_bg};
  color: {p['text']};
}}

/* Flat Matte Capsule Segmented Selector */
.boru-segmented {{
  background-color: {p['input']};
  border: none;
  border-radius: 9999px;
  padding: 3px;
}}

button.boru-seg-btn {{
  min-height: 26px;
  padding: 3px 12px;
  background-color: transparent;
  background-image: none;
  color: {p['muted']};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-seg-btn:hover {{
  color: {p['text']};
}}

button.boru-seg-btn-active {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  border: none;
}}

entry,
spinbutton,
.boru-entry {{
  min-height: 34px;
  padding: 5px 12px;
  background-color: {p['input']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 12px;
  font-size: 13px;
}}

entry:focus,
spinbutton:focus-within,
.boru-entry:focus {{
  background-color: {p['surface_hover']};
  border: none;
}}

textview,
textview text {{
  background-color: {p['input']};
  color: {p['text']};
  border: none;
}}

scrolledwindow {{
  background-color: transparent;
  border: none;
}}

listbox {{
  background-color: transparent;
  border: none;
}}

listbox row {{
  background-color: {p['surface']};
  color: {p['text']};
  border: none;
  border-radius: 12px;
  margin-bottom: 6px;
  padding: 6px 10px;
  transition: background-color 120ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
}}

.boru-sheet listbox row,
.boru-sheet-solo listbox row {{
  background-color: {p['canvas']};
}}

listbox row:hover {{
  background-color: {p['surface_hover']};
}}

listbox row:selected {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  border: none;
}}

/* Flat Matte Capsule Switch (fill-color-only state change) */
switch {{
  background-color: {p['input']};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-width: 42px;
  min-height: 22px;
  padding: 2px;
  transition: background-color 160ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

switch:checked {{
  background-color: {p['ok']};
  border: none;
}}

switch slider {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-width: 18px;
  min-height: 18px;
}}

/* Börü OS v2.0: 12px Knobless Full-Capsule Bar Slider (NO circular thumb at active end) */
scale {{
  min-height: 12px;
  padding: 4px 0;
}}

scale trough {{
  background-color: {p['input']};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

scale highlight {{
  background-color: {p['accent']};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

scale slider {{
  background-color: transparent;
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-width: 0px;
  min-height: 0px;
  padding: 0;
  margin: 0;
}}

progressbar trough {{
  background-color: {p['input']};
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

progressbar progress {{
  background-color: {p['accent']};
  border-radius: 9999px;
  min-height: 12px;
}}

popover > contents {{
  background-color: {p['surface']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 16px;
  padding: 8px;
}}

dropdown > button {{
  background-color: {p['input']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 9999px;
  padding: 5px 14px;
}}

.boru-badge {{
  padding: 3px 10px;
  border: none;
  border-radius: 10px;
  background-color: {p['input']};
  color: {p['muted']};
  font-family: "{font_mono}", monospace;
  font-size: 11px;
  font-weight: 600;
}}

.boru-badge-ok {{
  background-color: {p['input']};
  color: {p['ok']};
}}

.boru-badge-warn {{
  background-color: {p['input']};
  color: {p['warn']};
}}

.boru-badge-danger {{
  background-color: {p['input']};
  color: {p['danger']};
}}

.boru-badge-info {{
  background-color: {p['input']};
  color: {p['info']};
}}

.boru-empty-state,
.boru-error-state {{
  padding: 20px;
  background-color: {p['canvas']};
  border: none;
  border-radius: 16px;
}}

.boru-error-state {{
  background-color: {p['input']};
}}

.boru-toast {{
  background-color: {p['surface']};
  border: none;
  border-radius: 9999px;
  padding: 8px 16px;
  font-size: 12px;
  font-weight: 600;
}}

.boru-toast-ok {{
  color: {p['ok']};
}}

.boru-toast-warn {{
  color: {p['warn']};
}}

.boru-toast-danger {{
  color: {p['danger']};
}}

.boru-terminal-surface {{
  background-color: #2B3033;
  color: #F2E6D8;
  border: none;
  border-radius: 12px;
}}

flowbox {{
  background-color: transparent;
  border: none;
  padding: 0;
}}

flowboxchild {{
  background-color: transparent;
  border: none;
  padding: 0;
  margin: 0;
}}

.boru-store-sidebar {{
  background-color: transparent;
  background-image: none;
  border: none;
  border-radius: 0px;
  padding: 12px 0px 10px 10px;
}}

.boru-store-topbar {{
  background-color: transparent;
  background-image: none;
  border: none;
  border-radius: 0px;
  padding: 14px 20px 8px 20px;
}}

.boru-store-viewport {{
  background-color: transparent;
  border: none;
  padding: 10px 20px 20px 20px;
}}

.boru-store-card {{
  background-color: {p['canvas']};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 14px 16px;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

.boru-store-card:hover {{
  background-color: {p['surface_hover']};
}}

.boru-store-hero {{
  background-color: {p['canvas']};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 18px 20px;
}}

.boru-store-hero-title {{
  font-family: "{font_sans}", sans-serif;
  font-size: 24px;
  font-weight: 700;
  color: {p['text']};
}}

.boru-store-card-title {{
  font-family: "{font_sans}", sans-serif;
  font-size: 16px;
  font-weight: 700;
  color: {p['text']};
}}

.boru-store-body {{
  font-family: "{font_sans}", sans-serif;
  font-size: 14px;
  font-weight: 400;
  color: {p['text']};
}}

.boru-store-desc {{
  font-family: "{font_sans}", sans-serif;
  font-size: 13px;
  font-weight: 400;
  color: {p['muted']};
}}

.boru-store-price {{
  font-family: "{font_mono}", monospace;
  font-size: 22px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  color: {p['text']};
}}

.boru-store-price-old {{
  font-family: "{font_mono}", monospace;
  font-size: 12px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  color: {p['muted']};
}}

.boru-store-media {{
  background-color: {p['input']};
  border: none;
  border-radius: 12px;
}}

.boru-store-status-card {{
  background-color: {p['input']};
  border: none;
  border-radius: 16px;
  padding: 10px 12px;
  margin-right: 10px;
}}

button.boru-store-pill {{
  min-height: 32px;
  padding: 5px 14px;
  background-color: {p['input']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-store-pill:hover {{
  background-color: {p['surface_hover']};
}}

button.boru-store-pill-active {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  border: none;
  font-weight: 700;
}}

button.boru-store-pill-active:hover {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  opacity: 0.92;
}}

.boru-proton-native,
.boru-proton-platinum {{
  background-color: {p['input']};
  color: {p['ok']};
  border: none;
}}

.boru-proton-gold {{
  background-color: {p['input']};
  color: {p['info']};
  border: none;
}}

.boru-proton-silver,
.boru-proton-bronze {{
  background-color: {p['input']};
  color: {p['warn']};
  border: none;
}}

.boru-proton-borked {{
  background-color: {p['input']};
  color: {p['danger']};
  border: none;
}}

.boru-proton-pending {{
  background-color: {p['input']};
  color: {p['muted']};
  border: none;
}}

entry.boru-store-search {{
  min-height: 38px;
  padding: 6px 16px;
  font-size: 14px;
  background-color: {p['input']};
  color: {p['text']};
  border: none;
  border-radius: 9999px;
}}

entry.boru-store-search:focus {{
  background-color: {p['surface_hover']};
  border: none;
}}

button.boru-store-nav-sub {{
  min-height: 28px;
  padding: 4px 12px;
  margin-right: 10px;
  background-color: transparent;
  background-image: none;
  color: {p['muted']};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 500;
  transition: background-color 120ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
}}

button.boru-store-nav-sub:hover {{
  background-color: {p['input']};
  color: {p['text']};
}}

button.boru-store-nav-sub-active {{
  margin-right: 0px;
  padding-right: 22px;
  background-color: {sheet_bg};
  color: {p['text']};
  font-weight: 700;
  border: none;
  border-radius: 9999px 0px 0px 9999px;
}}
"""
