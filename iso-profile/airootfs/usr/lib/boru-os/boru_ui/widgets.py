"""Reusable flat-matte GTK4 widget builders for Boru OS applications."""

from __future__ import annotations

from typing import Callable

import gi  # type: ignore

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, Pango  # type: ignore


def clear_container(box: Gtk.Box) -> None:
    """Remove all children from a Gtk.Box cleanly."""
    child = box.get_first_child()
    while child is not None:
        nxt = child.get_next_sibling()
        box.remove(child)
        child = nxt


def make_section_label(text: str) -> Gtk.Label:
    lbl = Gtk.Label(label=text.upper())
    lbl.set_xalign(0.0)
    lbl.add_css_class("boru-section-label")
    return lbl


def make_heading(text: str) -> Gtk.Label:
    lbl = Gtk.Label(label=text)
    lbl.set_xalign(0.0)
    lbl.set_ellipsize(Pango.EllipsizeMode.END)
    lbl.add_css_class("boru-heading")
    return lbl


def make_muted_label(text: str, wrap: bool = True) -> Gtk.Label:
    lbl = Gtk.Label(label=text)
    lbl.set_xalign(0.0)
    lbl.set_wrap(wrap)
    lbl.add_css_class("boru-muted")
    return lbl


def make_badge(text: str, level: str = "neutral") -> Gtk.Label:
    lbl = Gtk.Label(label=text)
    lbl.add_css_class("boru-badge")
    if level in ("ok", "warn", "danger", "info"):
        lbl.add_css_class(f"boru-badge-{level}")
    return lbl


def make_button(
    label: str,
    variant: str = "default",
    on_click: Callable[[Gtk.Button], None] | None = None,
    tooltip: str | None = None,
) -> Gtk.Button:
    btn = Gtk.Button(label=label)
    btn.add_css_class("boru-btn")
    if variant == "primary":
        btn.add_css_class("boru-btn-primary")
    elif variant in ("ok", "warn", "danger", "flat"):
        btn.add_css_class(f"boru-btn-{variant}")
    if tooltip:
        btn.set_tooltip_text(tooltip)
    if on_click is not None:
        btn.connect("clicked", on_click)
    return btn


def make_card(title: str | None = None, tight: bool = False) -> tuple[Gtk.Box, Gtk.Box]:
    """Return (outer_card_box, inner_content_box) with borderless matte surface styling."""
    card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
    card.add_css_class("boru-card-tight" if tight else "boru-card")
    if title:
        card.append(make_section_label(title))
    content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
    card.append(content)
    return card, content


def make_metric_card(title: str, initial_value: str = "--", subtext: str = "") -> tuple[Gtk.Box, Gtk.Label, Gtk.Label]:
    """Return (card_box, metric_value_label, subtitle_label) using monospace tabular numerals."""
    card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
    card.add_css_class("boru-card-tight")
    card.set_hexpand(True)

    card.append(make_section_label(title))
    val_lbl = Gtk.Label(label=initial_value)
    val_lbl.set_xalign(0.0)
    val_lbl.set_ellipsize(Pango.EllipsizeMode.END)
    val_lbl.add_css_class("boru-metric")
    card.append(val_lbl)

    sub_lbl = Gtk.Label(label=subtext)
    sub_lbl.set_xalign(0.0)
    sub_lbl.set_ellipsize(Pango.EllipsizeMode.END)
    sub_lbl.add_css_class("boru-caption")
    sub_lbl.set_visible(bool(subtext))
    card.append(sub_lbl)
    return card, val_lbl, sub_lbl


def make_kv_row(key: str, value: str, mono_value: bool = True) -> Gtk.Box:
    row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
    k_lbl = Gtk.Label(label=key)
    k_lbl.set_xalign(0.0)
    k_lbl.set_hexpand(True)
    k_lbl.add_css_class("boru-muted")

    v_lbl = Gtk.Label(label=value)
    v_lbl.set_xalign(1.0)
    v_lbl.set_selectable(True)
    v_lbl.set_ellipsize(Pango.EllipsizeMode.MIDDLE)
    if mono_value:
        v_lbl.add_css_class("boru-mono")
    row.append(k_lbl)
    row.append(v_lbl)
    return row


def make_divider() -> Gtk.Separator:
    sep = Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL)
    sep.add_css_class("boru-divider")
    return sep


def make_empty_state(title: str, description: str) -> Gtk.Box:
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
    box.add_css_class("boru-empty-state")
    box.set_valign(Gtk.Align.CENTER)
    box.set_halign(Gtk.Align.CENTER)

    t = make_heading(title)
    t.set_halign(Gtk.Align.CENTER)
    d = make_muted_label(description)
    d.set_halign(Gtk.Align.CENTER)
    d.set_justify(Gtk.Justification.CENTER)
    box.append(t)
    box.append(d)
    return box


def make_error_state(title: str, error_text: str) -> Gtk.Box:
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
    box.add_css_class("boru-error-state")

    t = Gtk.Label(label=title)
    t.set_xalign(0.0)
    t.add_css_class("boru-heading")
    t.add_css_class("boru-danger-text")

    d = Gtk.Label(label=error_text)
    d.set_xalign(0.0)
    d.set_wrap(True)
    d.add_css_class("boru-mono")
    box.append(t)
    box.append(d)
    return box


def make_floating_sheet(child: Gtk.Widget, padding: int = 16) -> Gtk.Box:
    """Wrap single-view content inside a v2.0 20px floating matte sheet over the 82% shell."""
    sheet = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
    sheet.add_css_class("boru-sheet-solo")
    sheet.set_hexpand(True)
    sheet.set_vexpand(True)
    if padding > 0:
        child.set_margin_start(padding)
        child.set_margin_end(padding)
        child.set_margin_top(padding)
        child.set_margin_bottom(padding)
    child.set_hexpand(True)
    child.set_vexpand(True)
    sheet.append(child)
    return sheet


def make_v2_shell_layout(
    nav_items: list[tuple[str, str]],
    on_select: Callable[[str], None] | None = None,
    sidebar_title: str = "",
    sidebar_subtitle: str = "",
    sidebar_footer: Gtk.Widget | None = None,
    sidebar_width: int = 204,
) -> tuple[Gtk.Box, Gtk.Stack, dict[str, Gtk.Button], Callable[[str], None]]:
    """Build v2.0 translucent sidebar + connected active tab + 20px floating content sheet.

    Returns (shell_box, stack, nav_buttons, set_active).
    """
    shell_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=0)
    shell_box.set_hexpand(True)
    shell_box.set_vexpand(True)

    sidebar = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
    sidebar.add_css_class("boru-sidebar")
    sidebar.set_size_request(sidebar_width, -1)
    sidebar.set_hexpand(False)
    sidebar.set_vexpand(True)

    if sidebar_title or sidebar_subtitle:
        head = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        head.set_margin_start(10)
        head.set_margin_end(14)
        head.set_margin_top(4)
        head.set_margin_bottom(10)
        if sidebar_title:
            tl = make_heading(sidebar_title)
            head.append(tl)
        if sidebar_subtitle:
            sl = make_muted_label(sidebar_subtitle, wrap=False)
            sl.set_ellipsize(Pango.EllipsizeMode.END)
            sl.add_css_class("boru-caption")
            head.append(sl)
        sidebar.append(head)

    stack = Gtk.Stack()
    stack.set_transition_type(Gtk.StackTransitionType.CROSSFADE)
    stack.set_transition_duration(180)
    stack.set_hexpand(True)
    stack.set_vexpand(True)

    nav_buttons: dict[str, Gtk.Button] = {}

    def set_active(key: str) -> None:
        if stack.get_child_by_name(key) is not None:
            stack.set_visible_child_name(key)
        for k, b in nav_buttons.items():
            if k == key:
                b.add_css_class("boru-nav-item-active")
            else:
                b.remove_css_class("boru-nav-item-active")

    for key, label in nav_items:
        btn = Gtk.Button(label=label)
        btn.add_css_class("boru-nav-item")
        btn.set_hexpand(True)
        child_lbl = btn.get_child()
        if isinstance(child_lbl, Gtk.Label):
            child_lbl.set_xalign(0.0)
            child_lbl.set_ellipsize(Pango.EllipsizeMode.END)

        def _clicked(_b: Gtk.Button, k: str = key) -> None:
            set_active(k)
            if on_select is not None:
                on_select(k)

        btn.connect("clicked", _clicked)
        nav_buttons[key] = btn
        sidebar.append(btn)

    spacer = Gtk.Box()
    spacer.set_vexpand(True)
    sidebar.append(spacer)

    if sidebar_footer is not None:
        sidebar_footer.set_margin_end(10)
        sidebar_footer.set_margin_bottom(6)
        sidebar.append(sidebar_footer)

    sheet = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
    sheet.add_css_class("boru-sheet")
    sheet.set_hexpand(True)
    sheet.set_vexpand(True)
    sheet.append(stack)

    shell_box.append(sidebar)
    shell_box.append(sheet)
    return shell_box, stack, nav_buttons, set_active

