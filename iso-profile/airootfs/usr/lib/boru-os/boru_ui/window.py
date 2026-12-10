"""Standard Boru OS GTK4 Window & Application shell with 20px titlebar lock."""

from __future__ import annotations

import gi  # type: ignore

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, GLib, Gtk  # type: ignore

from .theme import ThemeManager


class BoruWindow(Gtk.ApplicationWindow):
    """Standard matte Boru OS GTK4 window with 20px titlebar and 14px circular controls."""

    def __init__(
        self,
        app: Gtk.Application,
        title: str,
        subtitle: str = "",
        width: int = 1040,
        height: int = 680,
        resizable: bool = True,
    ) -> None:
        super().__init__(application=app, title=title)
        self.set_default_size(width, height)
        self.set_resizable(resizable)
        self.add_css_class("boru-window")

        self.theme_manager = ThemeManager.get()
        self.theme_manager.register_window(self)

        # Custom 20px flat titlebar via Gtk.WindowHandle (no thick headerbar, no shadows)
        self._title_handle = Gtk.WindowHandle()
        self._title_handle.add_css_class("boru-titlebar")
        self._title_handle.set_vexpand(False)

        self._title_bar_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self._title_bar_box.set_hexpand(True)
        self._title_bar_box.set_valign(Gtk.Align.CENTER)

        self._left_slot = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self._left_slot.set_valign(Gtk.Align.CENTER)

        self._title_label = Gtk.Label(label=title)
        self._title_label.add_css_class("boru-titlebar-title")
        self._title_label.set_ellipsize(3)  # Pango.EllipsizeMode.END
        self._title_label.set_xalign(0.0)
        self._left_slot.append(self._title_label)

        self._subtitle_label = Gtk.Label(label=subtitle)
        self._subtitle_label.add_css_class("boru-titlebar-subtitle")
        self._subtitle_label.set_ellipsize(3)
        self._subtitle_label.set_visible(bool(subtitle))
        self._left_slot.append(self._subtitle_label)

        self._center_slot = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self._center_slot.set_hexpand(True)
        self._center_slot.set_halign(Gtk.Align.CENTER)
        self._center_slot.set_valign(Gtk.Align.CENTER)

        self._right_slot = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
        self._right_slot.set_halign(Gtk.Align.END)
        self._right_slot.set_valign(Gtk.Align.CENTER)

        # Top-right 14px circular window controls: Minimize (#5E8B7E), Maximize (#D49B35), Close (#C84B31)
        self._ctrl_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=2)
        self._ctrl_box.set_halign(Gtk.Align.END)
        self._ctrl_box.set_valign(Gtk.Align.CENTER)

        self._btn_min = self._make_ctrl_button("−", "Küçült", "boru-win-ctrl-min", lambda _b: self.minimize())
        self._btn_max = self._make_ctrl_button("□", "Büyüt / Küçült", "boru-win-ctrl-max", self._on_toggle_max)
        self._btn_close = self._make_ctrl_button("×", "Kapat", "boru-win-ctrl-close", lambda _b: self.close())

        self._ctrl_box.append(self._btn_min)
        if resizable:
            self._ctrl_box.append(self._btn_max)
        self._ctrl_box.append(self._btn_close)

        self._title_bar_box.append(self._left_slot)
        self._title_bar_box.append(self._center_slot)
        self._title_bar_box.append(self._right_slot)
        self._title_bar_box.append(self._ctrl_box)

        self._title_handle.set_child(self._title_bar_box)
        self.set_titlebar(self._title_handle)
        self.connect("notify::maximized", self._on_maximized_changed)

        # Root vertical layout: optional toast bar + body + optional statusbar
        self._root_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self._root_box.add_css_class("boru-canvas")
        self._root_box.set_vexpand(True)
        self._root_box.set_hexpand(True)

        self._toast_revealer = Gtk.Revealer()
        self._toast_revealer.set_transition_type(Gtk.RevealerTransitionType.SLIDE_DOWN)
        self._toast_revealer.set_transition_duration(180)
        self._toast_revealer.set_reveal_child(False)
        self._toast_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self._toast_box.set_margin_start(10)
        self._toast_box.set_margin_end(10)
        self._toast_box.set_margin_top(6)
        self._toast_label = Gtk.Label(label="")
        self._toast_label.set_xalign(0.0)
        self._toast_label.set_hexpand(True)
        self._toast_label.set_wrap(True)
        self._toast_box.add_css_class("boru-toast")
        self._toast_box.append(self._toast_label)
        self._toast_revealer.set_child(self._toast_box)
        self._toast_timeout_id: int | None = None

        self._body_container = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self._body_container.set_vexpand(True)
        self._body_container.set_hexpand(True)

        self._status_container = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self._status_container.add_css_class("boru-statusbar")
        self._status_container.set_visible(False)

        self._root_box.append(self._toast_revealer)
        self._root_box.append(self._body_container)
        self._root_box.append(self._status_container)
        self.set_child(self._root_box)

    def _make_ctrl_button(
        self,
        glyph: str,
        tooltip: str,
        role_class: str,
        callback,
    ) -> Gtk.Button:
        btn = Gtk.Button(label=glyph)
        btn.set_tooltip_text(tooltip)
        btn.set_focusable(False)
        btn.set_valign(Gtk.Align.CENTER)
        btn.add_css_class("boru-win-ctrl")
        btn.add_css_class(role_class)
        btn.connect("clicked", callback)

        motion = Gtk.EventControllerMotion()
        motion.connect("enter", lambda _c, _x, _y, b=btn: b.add_css_class("is-hovered"))
        motion.connect("leave", lambda _c, b=btn: b.remove_css_class("is-hovered"))
        btn.add_controller(motion)
        return btn

    def _on_toggle_max(self, _btn: Gtk.Button) -> None:
        if self.is_maximized():
            self.unmaximize()
        else:
            self.maximize()

    def _on_maximized_changed(self, _win, _pspec) -> None:
        self._btn_max.set_label("❐" if self.is_maximized() else "□")

    def set_header_title(self, title: str, subtitle: str | None = None) -> None:
        self.set_title(title)
        self._title_label.set_label(title)
        if subtitle is not None:
            self._subtitle_label.set_label(subtitle)
            self._subtitle_label.set_visible(bool(subtitle))

    def add_titlebar_widget(self, widget: Gtk.Widget, slot: str = "right") -> None:
        if slot == "left":
            self._left_slot.append(widget)
        elif slot == "center":
            self._center_slot.append(widget)
        else:
            self._right_slot.append(widget)

    def set_body(self, widget: Gtk.Widget) -> None:
        child = self._body_container.get_first_child()
        while child is not None:
            nxt = child.get_next_sibling()
            self._body_container.remove(child)
            child = nxt
        widget.set_vexpand(True)
        widget.set_hexpand(True)
        self._body_container.append(widget)

    def set_statusbar(self, widget: Gtk.Widget | None) -> None:
        child = self._status_container.get_first_child()
        while child is not None:
            nxt = child.get_next_sibling()
            self._status_container.remove(child)
            child = nxt
        if widget is None:
            self._status_container.set_visible(False)
            return
        widget.set_hexpand(True)
        self._status_container.append(widget)
        self._status_container.set_visible(True)

    def show_toast(self, message: str, level: str = "info", duration_ms: int = 3200) -> None:
        for cls in ("boru-toast-ok", "boru-toast-warn", "boru-toast-danger"):
            self._toast_box.remove_css_class(cls)
        if level == "ok":
            self._toast_box.add_css_class("boru-toast-ok")
        elif level == "warn":
            self._toast_box.add_css_class("boru-toast-warn")
        elif level == "danger":
            self._toast_box.add_css_class("boru-toast-danger")

        self._toast_label.set_label(message)
        self._toast_revealer.set_reveal_child(True)

        if self._toast_timeout_id is not None:
            GLib.source_remove(self._toast_timeout_id)
            self._toast_timeout_id = None

        def _hide() -> bool:
            self._toast_revealer.set_reveal_child(False)
            self._toast_timeout_id = None
            return False

        self._toast_timeout_id = GLib.timeout_add(duration_ms, _hide)


class BoruApplication(Gtk.Application):
    """Standard Boru OS GTK4 application wrapper."""

    def __init__(self, app_slug: str, flags: Gio.ApplicationFlags = Gio.ApplicationFlags.FLAGS_NONE) -> None:
        clean_slug = "".join(ch if ch.isalnum() else "" for ch in app_slug.lower()) or "app"
        super().__init__(application_id=f"org.boruos.{clean_slug}", flags=flags)
        self._theme_mgr: ThemeManager | None = None

    def do_startup(self) -> None:
        Gtk.Application.do_startup(self)
        self._theme_mgr = ThemeManager.get()
