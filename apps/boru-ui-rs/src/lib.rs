//! Shared Börü OS v2.0 UI library for native Rust + GTK4 applications.

pub mod css;
pub mod helpers;
pub mod theme;
pub mod tokens;
pub mod window;

pub use css::build_gtk4_css;
pub use helpers::{
    copy_text_to_clipboard, format_bytes, run_cmd_capture, send_text_to_borudrop, send_to_borudrop,
    spawn_detached,
};
pub use theme::ThemeController;
pub use tokens::{get_active_theme, load_palette, Palette, WINDOW_CONTROLS};
pub use window::BoruWindowShell;
