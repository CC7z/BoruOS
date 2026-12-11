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
