"""Live GTK4 ThemeManager synchronizing with boru-theme (Kum Beji / RAL 7016)."""

from __future__ import annotations

import weakref
from pathlib import Path
from typing import Callable

from .css import build_gtk4_css
from .tokens import DEFAULT_THEME_FILE, get_active_theme, get_palette, theme_file_path, theme_state_dir


class ThemeManager:
    """Singleton CSS provider and live file/timer monitor for GTK4 windows."""

    _instance: "ThemeManager | None" = None

    def __init__(self) -> None:
        import gi  # type: ignore

        gi.require_version("Gtk", "4.0")
        from gi.repository import Gdk, Gio, GLib, Gtk  # type: ignore

        self._Gtk = Gtk
        self._Gdk = Gdk
        self._Gio = Gio
        self._GLib = GLib

        self._mode: str = get_active_theme()
        self._provider = Gtk.CssProvider()
        self._display_bound = False
        self._windows: weakref.WeakSet[object] = weakref.WeakSet()
        self._callbacks: list[Callable[[str], None]] = []
        self._dir_monitor = None
        self._last_mtime: float = self._read_mtime()
        self._poll_id: int | None = None

        self._bind_provider()
        self._apply_css(self._mode)
        self._start_watching()

    @classmethod
    def get(cls) -> "ThemeManager":
        if cls._instance is None:
            cls._instance = cls()
        return cls._instance

    @property
    def mode(self) -> str:
        return self._mode

    @property
    def is_dark(self) -> bool:
        return self._mode == "dark"

    def palette(self) -> dict[str, str]:
        return get_palette(self._mode)

    def _read_mtime(self) -> float:
        for cand in (theme_file_path(), DEFAULT_THEME_FILE):
            try:
                if cand.is_file():
                    return float(cand.stat().st_mtime)
            except OSError:
                continue
        return 0.0

    def _bind_provider(self) -> None:
        if self._display_bound:
            return
        display = self._Gdk.Display.get_default()
        if display is not None:
            self._Gtk.StyleContext.add_provider_for_display(
                display,
                self._provider,
                self._Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION,
            )
            self._display_bound = True

    def _apply_css(self, mode: str) -> None:
        self._bind_provider()
        css_text = build_gtk4_css(mode)
        if hasattr(self._provider, "load_from_string"):
            self._provider.load_from_string(css_text)
        else:
            self._provider.load_from_data(css_text.encode("utf-8"))

        settings = self._Gtk.Settings.get_default()
        if settings is not None:
            try:
                settings.set_property("gtk-application-prefer-dark-theme", mode == "dark")
            except Exception:
                pass

    def _start_watching(self) -> None:
        # Watch the boru-os config directory so atomic mv-f replacements trigger immediately
        state_dir = theme_state_dir()
        try:
            state_dir.mkdir(parents=True, exist_ok=True)
            gdir = self._Gio.File.new_for_path(str(state_dir))
            mon = gdir.monitor_directory(self._Gio.FileMonitorFlags.NONE, None)
            mon.connect("changed", self._on_dir_changed)
            self._dir_monitor = mon
        except Exception:
            self._dir_monitor = None

        self._poll_id = self._GLib.timeout_add(1000, self._on_poll_tick)

    def _on_dir_changed(self, _monitor, file_obj, _other_file, event_type) -> None:
        if file_obj is not None:
            name = Path(file_obj.get_path() or "").name
            if name not in ("theme", ""):
                return
        self._GLib.idle_add(self.refresh)

    def _on_poll_tick(self) -> bool:
        mt = self._read_mtime()
        if mt != self._last_mtime:
            self._last_mtime = mt
            self.refresh()
        else:
            current = get_active_theme()
            if current != self._mode:
                self.refresh()
        return True

    def register_window(self, window: object) -> None:
        self._windows.add(window)
        self._sync_window_classes(window, self._mode)

    def subscribe(self, callback: Callable[[str], None]) -> None:
        if callback not in self._callbacks:
            self._callbacks.append(callback)

    def _sync_window_classes(self, win: object, mode: str) -> None:
        try:
            if mode == "dark":
                win.remove_css_class("boru-light")  # type: ignore[attr-defined]
                win.add_css_class("boru-dark")  # type: ignore[attr-defined]
            else:
                win.remove_css_class("boru-dark")  # type: ignore[attr-defined]
                win.add_css_class("boru-light")  # type: ignore[attr-defined]
        except Exception:
            pass

    def refresh(self) -> bool:
        new_mode = get_active_theme()
        self._last_mtime = self._read_mtime()
        if new_mode == self._mode and self._display_bound:
            return False

        self._mode = new_mode
        self._apply_css(new_mode)
        for win in list(self._windows):
            self._sync_window_classes(win, new_mode)
        for cb in list(self._callbacks):
            try:
                cb(new_mode)
            except Exception:
                pass
        return False

    def force_reload(self, mode: str | None = None) -> None:
        if mode in ("light", "dark"):
            self._mode = mode
        else:
            self._mode = get_active_theme()
        self._apply_css(self._mode)
        for win in list(self._windows):
            self._sync_window_classes(win, self._mode)
        for cb in list(self._callbacks):
            try:
                cb(self._mode)
            except Exception:
                pass
