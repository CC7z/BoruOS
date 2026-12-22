//! Live ThemeController synchronizing Rust GTK4 windows with boru-theme (Kum Beji / RAL 7016).

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use gtk4::gdk;
use gtk4::glib;
use gtk4::{CssProvider, Settings};

use crate::css::build_gtk4_css;
use crate::tokens::{get_active_theme, user_theme_file_path, DEFAULT_THEME_FILE};

struct ThemeState {
    mode: String,
    last_mtime: Option<SystemTime>,
    provider: CssProvider,
}

#[derive(Clone)]
pub struct ThemeController {
    inner: Rc<RefCell<ThemeState>>,
}

impl ThemeController {
    pub fn install() -> Self {
        let mode = get_active_theme();
        let provider = CssProvider::new();
        let last_mtime = read_theme_mtime();

        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let ctrl = Self {
            inner: Rc::new(RefCell::new(ThemeState {
                mode: mode.clone(),
                last_mtime,
                provider,
            })),
        };
        ctrl.apply(&mode);
        ctrl.start_polling();
        ctrl
    }

    pub fn mode(&self) -> String {
        self.inner.borrow().mode.clone()
    }

    pub fn apply(&self, mode: &str) {
        let css = build_gtk4_css(mode);
        self.inner.borrow().provider.load_from_string(&css);
        if let Some(settings) = Settings::default() {
            settings.set_gtk_application_prefer_dark_theme(mode == "dark");
        }
    }

    fn start_polling(&self) {
        let weak = Rc::downgrade(&self.inner);
        glib::timeout_add_local(Duration::from_millis(900), move || {
            let Some(state_rc) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let mt = read_theme_mtime();
            let cur_mode = get_active_theme();
            let mut st = state_rc.borrow_mut();
            if mt != st.last_mtime || cur_mode != st.mode {
                st.last_mtime = mt;
                st.mode = cur_mode.clone();
                let css = build_gtk4_css(&cur_mode);
                st.provider.load_from_string(&css);
                if let Some(settings) = Settings::default() {
                    settings.set_gtk_application_prefer_dark_theme(cur_mode == "dark");
                }
            }
            glib::ControlFlow::Continue
        });
    }
}

fn read_theme_mtime() -> Option<SystemTime> {
    for path in [user_theme_file_path(), DEFAULT_THEME_FILE.into()] {
        if let Ok(meta) = fs::metadata(path) {
            if let Ok(mt) = meta.modified() {
                return Some(mt);
            }
        }
    }
    None
}
