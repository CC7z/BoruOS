//! Börü OS v2.0 GTK4 CSS stylesheet generator (Rust parity with boru_ui/css.py).

use crate::tokens::{load_palette, FONT_MONO, FONT_SANS, WINDOW_CONTROLS};

pub fn build_gtk4_css(mode: &str) -> String {
    let p = load_palette(mode);
    let wc = &WINDOW_CONTROLS;
    let shell_bg = p.shell_rgba();
    let sheet_bg = p.sheet_rgba();

    format!(
        r#"/* Boru OS GTK4 Stylesheet v2.0 ({name}) - 0px Borderless Matte Translucent Shell */

window.boru-window,
window.boru-window.background {{
  background-color: {shell_bg};
  background-image: none;
  color: {text};
  font-family: "{sans}", "Liberation Sans", "DejaVu Sans", sans-serif;
  font-size: 13px;
  border: none;
  border-radius: 20px;
}}

.boru-canvas {{
  background-color: transparent;
  background-image: none;
  color: {text};
}}

.boru-titlebar {{
  min-height: {tb_h}px;
  background-color: transparent;
  background-image: none;
  color: {text};
  border: none;
  padding: 0 10px;
}}

.boru-titlebar-title {{
  font-family: "{sans}", sans-serif;
  font-size: 11px;
  font-weight: 700;
  color: {text};
  letter-spacing: 0.02em;
}}

.boru-titlebar-subtitle {{
  font-family: "{mono}", monospace;
  font-size: 10px;
  font-weight: 500;
  color: {muted};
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
  font-family: "{mono}", monospace;
  font-size: 10px;
  font-weight: 700;
  transition: all 160ms cubic-bezier(0.34, 1.32, 0.64, 1.0);
}}

button.boru-win-ctrl:hover,
button.boru-win-ctrl.is-hovered {{
  color: {glyph};
}}

button.boru-win-ctrl-min {{
  background-color: {c_min};
}}

button.boru-win-ctrl-max {{
  background-color: {c_max};
}}

button.boru-win-ctrl-close {{
  background-color: {c_close};
}}

.boru-sheet {{
  background-color: {sheet_bg};
  background-image: none;
  border: none;
  border-radius: 20px;
  margin: 2px 10px 10px 0px;
}}

.boru-sidebar {{
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 8px;
  border-radius: 12px;
  background-color: alpha({surface}, 0.32);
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
  color: {muted};
  font-size: 11px;
}}

.boru-card {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 14px 16px;
}}

.boru-card-tight {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 10px 12px;
}}

.boru-divider {{
  background-color: transparent;
  border: none;
  min-height: 8px;
  min-width: 8px;
}}

.boru-display {{
  font-family: "{sans}", sans-serif;
  font-size: 24px;
  font-weight: 700;
  color: {text};
}}

.boru-heading {{
  font-family: "{sans}", sans-serif;
  font-size: 15px;
  font-weight: 700;
  color: {text};
}}

.boru-section-label {{
  font-family: "{sans}", sans-serif;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.08em;
  color: {muted};
  padding-left: 8px;
}}

.boru-mono {{
  font-family: "{mono}", monospace;
  font-variant-numeric: tabular-nums;
}}

.boru-muted {{
  color: {muted};
}}

.boru-caption {{
  font-size: 11px;
  font-weight: 500;
  color: {muted};
}}

.boru-ok-text {{ color: {ok}; }}
.boru-warn-text {{ color: {warn}; }}
.boru-danger-text {{ color: {danger}; }}
.boru-info-text {{ color: {info}; }}

button.boru-btn,
button {{
  min-height: 30px;
  padding: 5px 14px;
  background-color: {input};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 9999px;
  font-family: "{sans}", sans-serif;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-btn:hover,
button:hover {{
  background-color: {hover};
}}

button.boru-btn:disabled,
button:disabled {{
  opacity: 0.48;
}}

button.boru-btn-primary {{
  background-color: {accent};
  background-image: none;
  color: {accent_c};
  border: none;
}}

button.boru-btn-primary:hover {{
  background-color: {accent};
  color: {accent_c};
  opacity: 0.92;
}}

button.boru-btn-ok {{
  background-color: {input};
  color: {ok};
  border: none;
}}

button.boru-btn-danger {{
  background-color: {input};
  color: {danger};
  border: none;
}}

button.boru-btn-danger:hover {{
  background-color: {danger};
  color: {accent_c};
}}

button.boru-btn-flat {{
  background-color: transparent;
  background-image: none;
  border: none;
}}

button.boru-btn-flat:hover {{
  background-color: {input};
}}

/* Capsule Tab Strip */
button.boru-tab {{
  min-height: 28px;
  padding: 4px 14px;
  background-color: transparent;
  background-image: none;
  color: {muted};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-tab:hover {{
  background-color: {input};
  color: {text};
}}

button.boru-tab-active {{
  background-color: {accent};
  color: {accent_c};
  border: none;
}}

/* Independent rounded navigation tabs */
button.boru-nav-item {{
  all: unset;
  min-height: 29px;
  padding: 4px 10px;
  margin: 2px;
  background-color: alpha({surface}, 0.28);
  background-image: none;
  color: {text};
  border: none;
  border-radius: 9999px;
  font-size: 13px;
  font-weight: 500;
  transition: background-color 160ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-nav-item:hover {{
  background-color: {input};
}}

button.boru-nav-item-active {{
  background-color: alpha({accent}, 0.20);
  color: {text};
  border: none;
  border-radius: 8px;
  font-weight: 700;
}}

button.boru-nav-item-active:hover {{
  background-color: {sheet_bg};
  color: {text};
}}

.boru-drop-hover {{
  background-color: {hover};
  border: none;
}}

/* Flat Matte Capsule Segmented Selector */
.boru-segmented {{
  background-color: {input};
  border: none;
  border-radius: 9999px;
  padding: 3px;
}}

button.boru-seg-btn {{
  min-height: 24px;
  padding: 3px 12px;
  background-color: transparent;
  background-image: none;
  color: {muted};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-seg-btn:hover {{
  color: {text};
}}

button.boru-seg-btn-active {{
  background-color: {accent};
  color: {accent_c};
  border: none;
}}

entry,
.boru-entry {{
  min-height: 34px;
  padding: 5px 14px;
  background-color: {input};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 9999px;
  font-size: 13px;
}}

entry:focus,
.boru-entry:focus {{
  background-color: {hover};
  border: none;
}}

dropdown > button {{
  background-color: {input};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 9999px;
  padding: 5px 14px;
}}

/* Flat Matte Capsule Switch */
switch {{
  background-color: alpha({muted}, 0.28);
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-width: 42px;
  min-height: 22px;
  padding: 2px;
  transition: background-color 160ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

switch:checked {{
  background-color: {accent};
  border: none;
}}

switch:checked slider {{ background-color: {accent_c}; }}
switch slider {{
  background-color: {muted};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-width: 18px;
  min-height: 18px;
}}

/* Börü OS v2.0: 12px Knobless Full-Capsule Bar Slider */
scale {{
  min-height: 12px;
  padding: 4px 0;
}}

scale trough {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

scale highlight,
progressbar progress {{
  margin: 0;
}}

scale highlight {{
  background-color: {accent};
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

scrolledwindow {{
  background-color: transparent;
  border: none;
}}

textview,
textview text {{
  background-color: {input};
  color: {text};
  border: none;
  border-radius: 12px;
}}

listbox {{
  background-color: transparent;
  border: none;
}}

listbox row {{
  background-color: {canvas};
  color: {text};
  border: none;
  border-radius: 12px;
  margin-bottom: 4px;
  padding: 6px 12px;
  transition: background-color 110ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
}}

listbox row:hover {{
  background-color: {hover};
}}

listbox row:selected {{
  background-color: {accent};
  color: {accent_c};
  border: none;
}}

flowbox {{
  background-color: transparent;
  border: none;
}}

flowboxchild {{
  background-color: {canvas};
  color: {text};
  border: none;
  border-radius: 16px;
  padding: 10px;
  transition: background-color 120ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
}}

flowboxchild:hover {{
  background-color: {hover};
}}

flowboxchild:selected {{
  background-color: {accent};
  color: {accent_c};
  border: none;
}}

popover > contents {{
  background-color: {surface};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 16px;
  padding: 8px;
}}

.boru-badge {{
  padding: 2px 9px;
  border: none;
  border-radius: 10px;
  background-color: {input};
  color: {muted};
  font-family: "{sans}", sans-serif;
  font-size: 12px;
  font-weight: 700;
}}

.boru-badge-ok {{ color: {ok}; }}
.boru-badge-warn {{ color: {warn}; }}
.boru-badge-danger {{ color: {danger}; }}
.boru-badge-info {{ color: {info}; }}

.boru-empty-state,
.boru-error-state {{
  padding: 24px;
  background-color: {canvas};
  border: none;
  border-radius: 16px;
}}

.boru-toast {{
  background-color: {surface};
  border: none;
  border-radius: 9999px;
  padding: 8px 16px;
  font-size: 12px;
  font-weight: 600;
}}

.boru-toast-ok {{ color: {ok}; }}
.boru-toast-warn {{ color: {warn}; }}
.boru-toast-danger {{ color: {danger}; }}

/* BörüFiles v2.0 layout helpers */
.boru-files-topbar {{
  background-color: transparent;
  border: none;
  padding: 12px 18px 6px 18px;
}}

.boru-files-subbar {{
  background-color: transparent;
  border: none;
  padding: 4px 18px 10px 18px;
}}

.boru-files-tab-chip {{
  background-color: transparent;
  border: none;
  border-radius: 9999px;
  padding: 0 2px;
}}

.boru-files-tab-chip-active {{
  background-color: {accent};
  border: none;
  border-radius: 9999px;
  padding: 0 4px;
}}

.boru-files-tab-chip-active button {{
  color: {accent_c};
  background-color: transparent;
}}

.boru-files-col-header {{
  background-color: {canvas};
  border: none;
  border-radius: 12px;
  padding: 4px 12px;
  margin: 0 18px 6px 18px;
}}

.boru-files-breadcrumb {{
  background-color: {input};
  border: none;
  border-radius: 9999px;
  padding: 2px 8px;
}}

.boru-files-actionbar {{
  background-color: {canvas};
  border: none;
  border-radius: 9999px;
  padding: 6px 14px;
  margin: 8px 18px 12px 18px;
}}

.boru-files-preview {{
  background-color: {canvas};
  border: none;
  border-radius: 16px;
  padding: 14px;
  margin: 0 16px 14px 8px;
}}

/* KurtGözü v2.0 layout & media helpers */
.boru-kg-topbar {{
  background-color: transparent;
  border: none;
  padding: 10px 16px 6px 16px;
}}

.boru-kg-stage {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  margin: 4px 12px 8px 12px;
}}

.boru-kg-inspector {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 14px;
  margin: 4px 12px 8px 0px;
}}

.boru-kg-filmstrip {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 8px 10px;
  margin: 0px 12px 12px 12px;
}}

button.boru-kg-thumb {{
  min-width: 72px;
  min-height: 66px;
  padding: 4px;
  border: none;
  border-radius: 12px;
  background-color: {input};
  background-image: none;
  color: {text};
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-kg-thumb:hover {{
  background-color: {hover};
}}

button.boru-kg-thumb-active {{
  background-color: {accent};
  color: {accent_c};
  border: none;
}}

button.boru-kg-thumb-active:hover {{
  background-color: {accent};
  color: {accent_c};
}}

button.boru-kg-live-pill {{
  background-color: {input};
  background-image: none;
  color: {warn};
  border: none;
  border-radius: 9999px;
  font-family: "{mono}", monospace;
  font-size: 11px;
  font-weight: 700;
  padding: 4px 12px;
}}

button.boru-kg-live-pill:hover {{
  background-color: {hover};
}}

button.boru-kg-live-pill-active {{
  background-color: {warn};
  color: {accent_c};
  border: none;
}}

button.boru-kg-live-pill-active:hover {{
  background-color: {warn};
  color: {accent_c};
}}

.boru-kg-video-osd {{
  background-color: {surface};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 10px 14px;
  margin: 10px 14px;
}}

progressbar.boru-kg-progress trough {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

progressbar.boru-kg-progress progress {{
  background-color: {accent};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

.boru-kg-format-tag {{
  font-family: "{mono}", monospace;
  font-size: 9px;
  font-weight: 700;
  color: {muted};
}}

button.boru-kg-thumb-active .boru-kg-format-tag {{
  color: {accent_c};
}}

/* BörüPad v2.0 layout & editor helpers */
.boru-pad-tabbar {{
  background-color: transparent;
  border: none;
  padding: 10px 16px 4px 16px;
}}

.boru-pad-toolbar {{
  background-color: transparent;
  border: none;
  padding: 4px 16px 6px 16px;
}}

.boru-pad-fmtbar {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 9999px;
  padding: 4px 10px;
  margin: 0px 16px 6px 16px;
}}

.boru-pad-findbar {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 8px 12px;
  margin: 0px 16px 6px 16px;
}}

.boru-pad-reloadbar {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 6px 14px;
  margin: 0px 16px 6px 16px;
  color: {warn};
}}

.boru-pad-editor-wrap {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  margin: 2px 12px 8px 12px;
}}

textview.boru-pad-editor,
textview.boru-pad-editor text {{
  background-color: transparent;
  background-image: none;
  color: {text};
  border: none;
  border-radius: 0px;
}}

.boru-pad-preview-wrap {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 18px 22px;
  margin: 2px 12px 8px 4px;
}}

.boru-pad-code-block {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 10px 12px;
}}

.boru-pad-quote {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 8px 14px;
  color: {muted};
}}

.boru-pad-th {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 8px;
  padding: 6px 10px;
  font-weight: 700;
  color: {text};
}}

.boru-pad-td {{
  background-color: {surface};
  background-image: none;
  border: none;
  border-radius: 8px;
  padding: 6px 10px;
  color: {text};
}}

.boru-pad-sidebar-doc {{
  background-color: transparent;
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 6px 10px;
  transition: background-color 120ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

.boru-pad-sidebar-doc:hover {{
  background-color: {input};
}}

.boru-pad-sidebar-doc-active {{
  background-color: {sheet_bg};
  border: none;
  border-radius: 12px;
  font-weight: 700;
}}

.boru-pad-sidebar-doc-active:hover {{
  background-color: {sheet_bg};
}}

checkbutton.boru-pad-check check {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 6px;
  min-width: 16px;
  min-height: 16px;
}}

checkbutton.boru-pad-check check:checked {{
  background-color: {ok};
  color: {accent_c};
  border: none;
}}

button.boru-pad-mini {{
  min-height: 22px;
  padding: 2px 8px;
  font-size: 11px;
  font-weight: 600;
  border: none;
  border-radius: 9999px;
  background-color: {input};
  color: {text};
}}

button.boru-pad-mini:hover {{
  background-color: {hover};
}}

/* BörüHesap v2.0 layout, keypad, Desmos & Bluebook helpers */
.boru-calc-display {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 14px 18px;
}}

.boru-calc-result {{
  font-family: "{mono}", monospace;
  font-variant-numeric: tabular-nums;
  font-size: 32px;
  font-weight: 700;
  color: {text};
}}

.boru-calc-preview {{
  font-family: "{mono}", monospace;
  font-variant-numeric: tabular-nums;
  font-size: 14px;
  color: {muted};
}}

button.boru-calc-key {{
  min-height: 44px;
  border: none;
  border-radius: 12px;
  background-color: {canvas};
  background-image: none;
  color: {text};
  font-family: "{mono}", monospace;
  font-size: 14px;
  font-weight: 600;
  transition: background-color 110ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-calc-key:hover {{
  background-color: {hover};
}}

button.boru-calc-key-op {{
  background-color: {input};
  color: {warn};
  font-weight: 700;
}}

button.boru-calc-key-op:hover {{
  background-color: {hover};
}}

button.boru-calc-key-eq {{
  background-color: {accent};
  color: {accent_c};
  font-weight: 700;
}}

button.boru-calc-key-eq:hover {{
  background-color: {accent};
  color: {accent_c};
  opacity: 0.92;
}}

button.boru-calc-key-fn {{
  background-color: {input};
  color: {info};
  font-size: 12px;
  font-weight: 600;
}}

button.boru-calc-key-fn:hover {{
  background-color: {hover};
}}

.boru-graph-row {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 8px 10px;
}}

.boru-graph-canvas {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
}}

button.boru-graph-color-dot {{
  min-width: 14px;
  min-height: 14px;
  padding: 0;
  border: none;
  border-radius: 9999px;
  background-image: none;
}}

.boru-bluebook-pill {{
  background-color: {input};
  background-image: none;
  color: {info};
  border: none;
  border-radius: 9999px;
  padding: 3px 10px;
  font-family: "{mono}", monospace;
  font-size: 11px;
  font-weight: 700;
}}

/* BörüTerminal v2.0 */
.boru-term-sheet {{
  background-color: {sheet_bg};
  background-image: none;
  border: none;
  border-radius: 20px;
  margin: 2px 10px 10px 10px;
}}

.boru-term-topbar {{
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 6px 10px 4px 10px;
}}

.boru-term-tab-pill {{
  background-color: transparent;
  background-image: none;
  color: {muted};
  border: none;
  border-radius: 9999px;
  padding: 2px 4px 2px 10px;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

.boru-term-tab-pill:hover {{
  background-color: {input};
  color: {text};
}}

.boru-term-tab-pill-active {{
  background-color: {accent};
  color: {accent_c};
}}

.boru-term-tab-pill-active:hover {{
  background-color: {accent};
  color: {accent_c};
}}

button.boru-term-tab-btn {{
  min-height: 24px;
  padding: 2px 6px;
  background-color: transparent;
  background-image: none;
  color: inherit;
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
}}

button.boru-term-tab-btn:hover {{
  background-color: transparent;
}}

button.boru-term-tab-close {{
  min-width: 20px;
  min-height: 20px;
  padding: 0;
  background-color: transparent;
  background-image: none;
  color: inherit;
  border: none;
  border-radius: 9999px;
  font-size: 11px;
  font-weight: 700;
}}

button.boru-term-tab-close:hover {{
  background-color: {hover};
  color: {text};
}}

.boru-term-tab-pill-active button.boru-term-tab-close:hover {{
  background-color: {danger};
  color: {accent_c};
}}

.boru-term-su-pill {{
  background-color: {input};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 9999px;
  padding: 2px 6px 2px 10px;
}}

.boru-term-su-pill-root {{
  background-color: {danger};
  color: {accent_c};
}}

.boru-term-su-label {{
  font-family: "{mono}", monospace;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.04em;
}}

switch.boru-su-switch:checked {{
  background-color: {danger};
  border: none;
}}

.boru-term-su-pill-root switch.boru-su-switch:checked {{
  background-color: {canvas};
}}

.boru-term-su-pill-root switch.boru-su-switch slider {{
  background-color: {accent_c};
}}

.boru-term-root-banner {{
  background-color: {danger};
  background-image: none;
  color: {accent_c};
  border: none;
  border-radius: 12px;
  padding: 6px 12px;
  margin: 2px 10px 4px 10px;
  font-size: 12px;
  font-weight: 700;
}}

.boru-term-pane {{
  background-color: transparent;
  background-image: none;
  border: none;
  border-radius: 14px;
}}

.boru-term-pane-indicator {{
  min-height: 3px;
  border: none;
  border-radius: 9999px;
  background-color: transparent;
  margin: 0 12px 2px 12px;
}}

.boru-term-pane-indicator-active {{
  background-color: {accent};
}}

.boru-term-pane-indicator-root {{
  background-color: {danger};
}}

paned.boru-term-paned > separator {{
  background-color: {input};
  background-image: none;
  border: none;
  min-width: 4px;
  min-height: 4px;
}}

.boru-term-searchbar,
.boru-term-settings {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 8px 12px;
  margin: 4px 10px;
}}

.boru-term-hover-edge {{
  background-color: transparent;
  background-image: none;
  border: none;
}}

.boru-term-edge-handle {{
  background-color: {muted};
  opacity: 0.42;
  border: none;
  border-radius: 9999px;
  min-width: 4px;
  min-height: 44px;
  margin-left: 3px;
}}

.boru-term-drawer {{
  background-color: {shell_bg};
  background-image: none;
  border: none;
  border-radius: 0px 20px 20px 0px;
  padding: 12px 0px 12px 10px;
}}

.boru-term-badge-root {{
  background-color: {danger};
  color: {accent_c};
  border: none;
  border-radius: 9999px;
  padding: 1px 7px;
  font-family: "{mono}", monospace;
  font-size: 10px;
  font-weight: 700;
}}

.boru-term-badge-win {{
  background-color: {info};
  color: {accent_c};
  border: none;
  border-radius: 9999px;
  padding: 1px 7px;
  font-family: "{mono}", monospace;
  font-size: 10px;
  font-weight: 700;
}}

.boru-term-popover > contents {{
  background-color: {surface};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 16px;
  padding: 6px;
}}

.boru-term-popover button {{
  background-color: transparent;
  border-radius: 12px;
  padding: 6px 12px;
  font-size: 12px;
  font-weight: 600;
}}

.boru-term-popover button:hover {{
  background-color: {input};
}}

/* BörüArchive v2.0 */
.boru-arc-tree {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 8px;
}}

button.boru-arc-tree-row {{
  min-height: 28px;
  padding: 4px 10px;
  border: none;
  border-radius: 10px;
  background-color: transparent;
  background-image: none;
  color: {text};
  font-size: 12px;
  font-weight: 500;
  transition: background-color 120ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-arc-tree-row:hover {{
  background-color: {input};
}}

button.boru-arc-tree-row-active {{
  background-color: {accent};
  color: {accent_c};
  font-weight: 700;
}}

button.boru-arc-tree-row-active:hover {{
  background-color: {accent};
  color: {accent_c};
}}

listview.boru-arc-listview {{
  background-color: transparent;
  background-image: none;
  border: none;
}}

listview.boru-arc-listview > row {{
  border: none;
  border-radius: 12px;
  padding: 5px 10px;
  margin: 2px 0;
  background-color: {canvas};
  color: {text};
}}

listview.boru-arc-listview > row:hover {{
  background-color: {hover};
}}

listview.boru-arc-listview > row:selected {{
  background-color: {accent};
  color: {accent_c};
}}

.boru-arc-breadcrumb {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 9999px;
  padding: 3px 10px;
}}

.boru-arc-warn-banner {{
  background-color: {danger};
  background-image: none;
  color: {accent_c};
  border: none;
  border-radius: 12px;
  padding: 8px 12px;
  font-weight: 700;
  font-size: 12px;
}}

.boru-arc-info-banner {{
  background-color: {input};
  background-image: none;
  color: {info};
  border: none;
  border-radius: 12px;
  padding: 8px 12px;
  font-weight: 600;
  font-size: 12px;
}}

.boru-arc-strength-track {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 10px;
}}

.boru-arc-strength-fill-weak {{
  background-color: {danger};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 10px;
}}

.boru-arc-strength-fill-mid {{
  background-color: {warn};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 10px;
}}

.boru-arc-strength-fill-strong {{
  background-color: {ok};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 10px;
}}

.boru-arc-progress progressbar > trough {{
  min-height: 12px;
  border-radius: 9999px;
  background-color: {input};
  background-image: none;
  border: none;
}}

.boru-arc-progress progressbar > trough > progress {{
  min-height: 12px;
  border-radius: 9999px;
  background-color: {accent};
  background-image: none;
  border: none;
}}

paned.boru-arc-paned > separator {{
  background-color: {input};
  background-image: none;
  min-width: 6px;
  min-height: 6px;
  border: none;
}}

.boru-arc-disk-protected {{
  background-color: {input};
  background-image: none;
  color: {danger};
  border: none;
  border-radius: 9999px;
  padding: 2px 10px;
  font-family: "{mono}", monospace;
  font-size: 11px;
  font-weight: 700;
}}

/* BörüKesit v2.0 */
.boru-kesit-canvas {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
}}

.boru-kesit-countdown {{
  background-color: {warn};
  background-image: none;
  color: {accent_c};
  border: none;
  border-radius: 12px;
  padding: 8px 14px;
  font-weight: 700;
  font-size: 13px;
}}

.boru-kesit-loupe {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
}}

.boru-kesit-swatch {{
  border: none;
  border-radius: 14px;
}}

button.boru-kesit-color-dot {{
  min-width: 22px;
  min-height: 22px;
  padding: 0;
  border: none;
  border-radius: 9999px;
  background-image: none;
  transition: all 140ms cubic-bezier(0.34, 1.32, 0.64, 1.0);
}}

button.boru-kesit-color-dot-active {{
  min-width: 26px;
  min-height: 26px;
}}

.boru-kesit-gallery-card {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 10px;
}}

.boru-kesit-proto-pill {{
  background-color: {input};
  background-image: none;
  color: {ok};
  border: none;
  border-radius: 9999px;
  padding: 3px 10px;
  font-family: "{mono}", monospace;
  font-size: 10px;
  font-weight: 700;
}}

/* BörüAyar v2.0 */
entry.boru-ayar-sidebar-search {{
  background-color: {input};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 12px;
  padding: 6px 10px;
  margin: 4px 10px 8px 4px;
  font-size: 12px;
}}

.boru-ayar-hero-card {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 16px 18px;
}}

.boru-ayar-metric-val {{
  font-family: "{mono}", monospace;
  font-variant-numeric: tabular-nums;
  font-size: 22px;
  font-weight: 700;
  color: {text};
}}

.boru-ayar-row {{
  background-color: {surface};
  background-image: none;
  border: none;
  border-radius: 12px;
  padding: 10px 14px;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

.boru-ayar-row:hover {{
  background-color: {hover};
}}

button.boru-ayar-swatch-light {{
  background-color: #F2E6D8;
  background-image: none;
  color: #2B3033;
  border: none;
  border-radius: 16px;
  padding: 14px 18px;
  font-weight: 700;
  transition: background-color 180ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-ayar-swatch-dark {{
  background-color: #2B3033;
  background-image: none;
  color: #F2E6D8;
  border: none;
  border-radius: 16px;
  padding: 14px 18px;
  font-weight: 700;
  transition: background-color 180ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-ayar-swatch-active {{
  padding: 14px 20px;
  border: none;
}}

.boru-ayar-swatch-pill {{
  background-color: {accent};
  background-image: none;
  color: {accent_c};
  border: none;
  border-radius: 9999px;
  padding: 2px 10px;
  font-size: 10px;
  font-weight: 700;
}}

.boru-ayar-revert-banner {{
  background-color: {warn};
  background-image: none;
  color: {accent_c};
  border: none;
  border-radius: 16px;
  padding: 12px 16px;
  font-weight: 700;
}}

.boru-ayar-cam-frame {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 10px;
}}

progressbar.boru-ayar-meter trough {{
  background-color: {input};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

progressbar.boru-ayar-meter progress {{
  background-color: {accent};
  background-image: none;
  border: none;
  border-radius: 9999px;
  min-height: 12px;
}}

button.boru-ayar-search-hit {{
  background-color: {canvas};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 16px;
  padding: 12px 16px;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-ayar-search-hit:hover {{
  background-color: {hover};
}}
window.boru-window button:not(.boru-win-ctrl), .boru-segmented, .boru-files-tab-chip,
.boru-files-tab-chip-active, .boru-files-breadcrumb, entry, dropdown {{
  border-radius: 8px;
}}
.boru-sidebar list, .boru-sidebar row, .dizin list, .dizin flowbox {{
  background-color: transparent;
}}
.dizin {{ background-color: {canvas}; }}
.dizin .boru-files-subbar {{ padding: 6px 10px; }}
.dizin .boru-files-subbar button, .boru-titlebar .boru-files-breadcrumb button {{
  min-height: 24px;
  min-width: 22px;
  padding: 3px 6px;
}}
.dizin .boru-files-subbar entry {{ min-height: 26px; padding: 2px 8px; }}
.boru-titlebar .boru-files-breadcrumb {{ padding: 1px 4px; }}
window.otag.background {{ background-color: alpha({canvas}, 0.94); border-radius: 0; }}
window.otag flowboxchild, .goru-grid flowboxchild {{ background: transparent; padding: 2px; }}
window.otag button.tile {{ all: unset; background-color: transparent; border: none; padding: 16px 8px; font-weight: 600; }}
window.otag button.tile:hover, window.otag button.tile:focus-visible {{ background: alpha({accent}, 0.16); }}
.otag .controls {{ padding: 10px; background: alpha({surface}, 0.78); border-radius: 16px; }}
window.kesit-overlay.background {{ background: rgba(15,23,32,0.24); border-radius: 0; }}
.kesit-controls, .kesit-tools {{ padding: 8px; border-radius: 14px; background: {surface}; }}
.kesit-tools button, .kesit-controls button {{ padding: 4px 9px; min-height: 28px; }}
button.photo {{ padding: 0; border-radius: 8px; }}
"#,
        name = p.name,
        shell_bg = shell_bg,
        sheet_bg = sheet_bg,
        canvas = p.canvas,
        surface = p.surface,
        input = p.input,
        hover = p.surface_hover,
        text = p.text,
        muted = p.muted,
        accent = p.accent,
        accent_c = p.accent_contrast,
        ok = p.ok,
        warn = p.warn,
        danger = p.danger,
        info = p.info,
        sans = FONT_SANS,
        mono = FONT_MONO,
        tb_h = wc.titlebar_height,
        ctrl_sz = wc.control_size,
        glyph = wc.glyph,
        c_min = wc.minimize,
        c_max = wc.maximize,
        c_close = wc.close,
    )
}
