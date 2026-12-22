//! Standard Börü OS v2.0 GTK4 window shell with 20px titlebar and 14px circular controls.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, EventControllerMotion, Label,
    Orientation, Revealer, RevealerTransitionType, WindowHandle,
};

#[derive(Clone)]
pub struct BoruWindowShell {
    pub window: ApplicationWindow,
    title_label: Label,
    subtitle_label: Label,
    body_container: GtkBox,
    status_container: GtkBox,
    toast_revealer: Revealer,
    toast_box: GtkBox,
    toast_label: Label,
    toast_gen: Rc<Cell<u64>>,
}

impl BoruWindowShell {
    pub fn new(
        app: &Application,
        title: &str,
        subtitle: &str,
        width: i32,
        height: i32,
        resizable: bool,
    ) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .title(title)
            .default_width(width)
            .default_height(height)
            .resizable(resizable)
            .build();
        window.add_css_class("boru-window");

        // Custom 20px flat titlebar (transparent over translucent shell)
        let title_handle = WindowHandle::new();
        title_handle.add_css_class("boru-titlebar");
        title_handle.set_vexpand(false);

        let bar_box = GtkBox::new(Orientation::Horizontal, 8);
        bar_box.set_hexpand(true);
        bar_box.set_valign(Align::Center);

        let left = GtkBox::new(Orientation::Horizontal, 8);
        left.set_valign(Align::Center);
        let title_label = Label::new(Some(title));
        title_label.add_css_class("boru-titlebar-title");
        title_label.set_xalign(0.0);
        left.append(&title_label);

        let subtitle_label = Label::new(Some(subtitle));
        subtitle_label.add_css_class("boru-titlebar-subtitle");
        subtitle_label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        subtitle_label.set_visible(!subtitle.is_empty());
        left.append(&subtitle_label);

        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);

        let ctrl_box = GtkBox::new(Orientation::Horizontal, 2);
        ctrl_box.set_halign(Align::End);
        ctrl_box.set_valign(Align::Center);

        let btn_min = make_ctrl_button("−", "Küçült", "boru-win-ctrl-min");
        {
            let win = window.clone();
            btn_min.connect_clicked(move |_| win.minimize());
        }
        ctrl_box.append(&btn_min);

        if resizable {
            let btn_max = make_ctrl_button("□", "Büyüt / Küçült", "boru-win-ctrl-max");
            {
                let win = window.clone();
                btn_max.connect_clicked(move |_| {
                    if win.is_maximized() {
                        win.unmaximize();
                    } else {
                        win.maximize();
                    }
                });
            }
            {
                let max_btn = btn_max.clone();
                window.connect_maximized_notify(move |w| {
                    max_btn.set_label(if w.is_maximized() { "❐" } else { "□" });
                });
            }
            ctrl_box.append(&btn_max);
        }

        let btn_close = make_ctrl_button("×", "Kapat", "boru-win-ctrl-close");
        {
            let win = window.clone();
            btn_close.connect_clicked(move |_| win.close());
        }
        ctrl_box.append(&btn_close);

        bar_box.append(&left);
        bar_box.append(&spacer);
        bar_box.append(&ctrl_box);
        title_handle.set_child(Some(&bar_box));
        window.set_titlebar(Some(&title_handle));

        let root_box = GtkBox::new(Orientation::Vertical, 0);
        root_box.add_css_class("boru-canvas");
        root_box.set_hexpand(true);
        root_box.set_vexpand(true);

        let toast_revealer = Revealer::new();
        toast_revealer.set_transition_type(RevealerTransitionType::SlideDown);
        toast_revealer.set_transition_duration(180);
        toast_revealer.set_reveal_child(false);
        let toast_box = GtkBox::new(Orientation::Horizontal, 8);
        toast_box.add_css_class("boru-toast");
        toast_box.set_halign(Align::Center);
        toast_box.set_margin_top(4);
        toast_box.set_margin_bottom(2);
        let toast_label = Label::new(Some(""));
        toast_label.set_xalign(0.0);
        toast_box.append(&toast_label);
        toast_revealer.set_child(Some(&toast_box));

        let body_container = GtkBox::new(Orientation::Vertical, 0);
        body_container.set_hexpand(true);
        body_container.set_vexpand(true);

        let status_container = GtkBox::new(Orientation::Horizontal, 10);
        status_container.add_css_class("boru-statusbar");
        status_container.set_visible(false);

        root_box.append(&toast_revealer);
        root_box.append(&body_container);
        root_box.append(&status_container);
        window.set_child(Some(&root_box));

        Self {
            window,
            title_label,
            subtitle_label,
            body_container,
            status_container,
            toast_revealer,
            toast_box,
            toast_label,
            toast_gen: Rc::new(Cell::new(0)),
        }
    }

    pub fn set_header_title(&self, title: &str, subtitle: &str) {
        self.window.set_title(Some(title));
        self.title_label.set_label(title);
        self.subtitle_label.set_label(subtitle);
        self.subtitle_label.set_visible(!subtitle.is_empty());
    }

    pub fn set_body(&self, widget: &impl IsA<gtk4::Widget>) {
        while let Some(child) = self.body_container.first_child() {
            self.body_container.remove(&child);
        }
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        self.body_container.append(widget);
    }

    pub fn set_statusbar(&self, widget: Option<&impl IsA<gtk4::Widget>>) {
        while let Some(child) = self.status_container.first_child() {
            self.status_container.remove(&child);
        }
        if let Some(w) = widget {
            w.set_hexpand(true);
            self.status_container.append(w);
            self.status_container.set_visible(true);
        } else {
            self.status_container.set_visible(false);
        }
    }

    pub fn show_toast(&self, message: &str, level: &str) {
        for cls in ["boru-toast-ok", "boru-toast-warn", "boru-toast-danger"] {
            self.toast_box.remove_css_class(cls);
        }
        match level {
            "ok" => self.toast_box.add_css_class("boru-toast-ok"),
            "warn" => self.toast_box.add_css_class("boru-toast-warn"),
            "danger" => self.toast_box.add_css_class("boru-toast-danger"),
            _ => {}
        }
        self.toast_label.set_label(message);
        self.toast_revealer.set_reveal_child(true);

        let next_gen = self.toast_gen.get().wrapping_add(1);
        self.toast_gen.set(next_gen);
        let rev = self.toast_revealer.clone();
        let gen_ref = self.toast_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(3200), move || {
            if gen_ref.get() == next_gen {
                rev.set_reveal_child(false);
            }
        });
    }

    pub fn present(&self) {
        self.window.present();
    }

    pub fn close(&self) {
        self.window.close();
    }
}

fn make_ctrl_button(glyph: &str, tooltip: &str, role_class: &str) -> Button {
    let btn = Button::with_label(glyph);
    btn.set_tooltip_text(Some(tooltip));
    btn.set_focusable(false);
    btn.set_valign(Align::Center);
    btn.add_css_class("boru-win-ctrl");
    btn.add_css_class(role_class);

    let motion = EventControllerMotion::new();
    let b_enter = btn.clone();
    motion.connect_enter(move |_, _, _| b_enter.add_css_class("is-hovered"));
    let b_leave = btn.clone();
    motion.connect_leave(move |_| b_leave.remove_css_class("is-hovered"));
    btn.add_controller(motion);
    btn
}
