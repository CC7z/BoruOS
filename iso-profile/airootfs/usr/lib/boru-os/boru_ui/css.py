"""Valid GTK4 CSS stylesheet generator for Boru OS applications.

Strictly flat matte surfaces, 0px borderless tonal separation, 10px rounded cards,
zero elevation effects, local IBM Plex Sans and JetBrains Mono typography, and 20px titlebar lock.
"""

from __future__ import annotations

from .tokens import TYPOGRAPHY, WINDOW_CONTROLS, get_palette


def build_gtk4_css(mode: str = "light") -> str:
    """Build valid concrete-color GTK4 CSS for Kum Beji (light) or RAL 7016 (dark)."""
    p = get_palette(mode)
    wc = WINDOW_CONTROLS
    font_sans = TYPOGRAPHY["sans"]
    font_mono = TYPOGRAPHY["mono"]
    tb_h = wc["titlebar_height"]
    ctrl_sz = wc["control_size"]

    return f"""/* Boru OS GTK4 Stylesheet ({p['name']}) - 0px Borderless Matte Surfaces */

window.boru-window,
window.boru-window.background {{
  background-color: {p['canvas']};
  background-image: none;
  color: {p['text']};
  font-family: "{font_sans}", "Liberation Sans", "DejaVu Sans", sans-serif;
  font-size: 13px;
  border: none;
}}

.boru-canvas {{
  background-color: {p['canvas']};
  background-image: none;
  color: {p['text']};
}}

.boru-titlebar {{
  min-height: {tb_h}px;
  background-color: {p['surface']};
  background-image: none;
  color: {p['text']};
  border: none;
  padding: 0 8px;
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

.boru-toolbar {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  padding: 6px 10px;
}}

.boru-statusbar {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  padding: 4px 10px;
  color: {p['muted']};
  font-size: 11px;
}}

.boru-sidebar {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  padding: 10px;
}}

.boru-card {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 10px;
  padding: 14px;
}}

.boru-card-tight {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 10px;
  padding: 10px 12px;
}}

.boru-row {{
  background-color: {p['surface']};
  background-image: none;
  border: none;
  border-radius: 10px;
  padding: 8px 12px;
  transition: background-color 90ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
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
  padding: 5px 12px;
  background-color: {p['input']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 10px;
  font-family: "{font_sans}", sans-serif;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 120ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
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
  padding: 4px 12px;
  background-color: transparent;
  background-image: none;
  color: {p['muted']};
  border: none;
  border-radius: 10px;
  font-size: 12px;
  font-weight: 600;
}}

button.boru-tab:hover {{
  background-color: {p['input']};
  color: {p['text']};
}}

button.boru-tab-active {{
  background-color: {p['surface']};
  background-image: none;
  color: {p['text']};
  border: none;
}}

button.boru-nav-item {{
  min-height: 32px;
  padding: 6px 12px;
  background-color: transparent;
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 10px;
  font-size: 12px;
  font-weight: 500;
}}

button.boru-nav-item:hover {{
  background-color: {p['input']};
}}

button.boru-nav-item-active {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  border: none;
  font-weight: 700;
}}

entry,
spinbutton,
.boru-entry {{
  min-height: 32px;
  padding: 5px 10px;
  background-color: {p['input']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 10px;
  font-size: 12px;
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
  border-radius: 10px;
  margin-bottom: 6px;
  padding: 6px 10px;
}}

listbox row:selected {{
  background-color: {p['accent']};
  color: {p['accent_contrast']};
  border: none;
}}

switch {{
  background-color: {p['input']};
  border: none;
  border-radius: 9999px;
  min-width: 38px;
  min-height: 20px;
}}

switch:checked {{
  background-color: {p['ok']};
  border: none;
}}

switch slider {{
  background-color: {p['surface']};
  border: none;
  border-radius: 9999px;
  min-width: 16px;
  min-height: 16px;
}}

scale trough {{
  background-color: {p['input']};
  border: none;
  border-radius: 6px;
  min-height: 6px;
}}

scale highlight {{
  background-color: {p['accent']};
  border-radius: 6px;
}}

scale slider {{
  background-color: {p['accent']};
  border: none;
  border-radius: 9999px;
  min-width: 14px;
  min-height: 14px;
}}

progressbar trough {{
  background-color: {p['input']};
  border: none;
  border-radius: 6px;
  min-height: 8px;
}}

progressbar progress {{
  background-color: {p['accent']};
  border-radius: 6px;
}}

popover > contents {{
  background-color: {p['surface']};
  background-image: none;
  color: {p['text']};
  border: none;
  border-radius: 10px;
  padding: 8px;
}}

.boru-badge {{
  padding: 3px 9px;
  border: none;
  border-radius: 8px;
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
  background-color: {p['surface']};
  border: none;
  border-radius: 10px;
}}

.boru-error-state {{
  background-color: {p['input']};
}}

.boru-toast {{
  background-color: {p['surface']};
  border: none;
  border-radius: 10px;
  padding: 8px 14px;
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
  border-radius: 10px;
}}
"""
