use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::time::Duration;

use gtk4::glib;

use crate::config::{self, Config};
use crate::notifications::hook_server::{HookServer, SocketMessage};
use crate::session::manager::SessionManager;
use crate::theme;
use crate::toplevel_monitor::{ToplevelEvent, ToplevelMonitor};

const ZOOM_SAVE_DEBOUNCE_MS: u64 = 500;

/// Shared application state across all windows.
pub struct AppState {
    pub config: Rc<RefCell<Config>>,
    /// The socket message receiver — taken by the first window that sets up polling.
    pub hook_rx: RefCell<Option<mpsc::Receiver<SocketMessage>>>,
    /// Toplevel events from the Wayland foreign-toplevel-list protocol — taken
    /// by the quake window to detect external dialogs.
    pub toplevel_rx: RefCell<Option<mpsc::Receiver<ToplevelEvent>>>,
    pub socket_path: PathBuf,
    pub quake: bool,
    _hook_server: HookServer,
    /// Display-wide CSS provider updated dynamically when zoom changes.
    theme_provider: RefCell<Option<gtk4::CssProvider>>,
    /// Weak handles to every live window's SessionManager so global zoom updates
    /// apply to all open terminals across normal, secondary, and dropdown windows.
    managers: RefCell<Vec<Weak<RefCell<SessionManager>>>>,
    zoom_save_source: Rc<Cell<Option<glib::SourceId>>>,
}

impl AppState {
    pub fn new(quake: bool) -> Self {
        let config = Rc::new(RefCell::new(Config::load()));

        let hook_server = HookServer::new();
        let socket_path = hook_server.socket_path().clone();
        let hook_rx = hook_server.start();

        if config.borrow().agent_teams_shim {
            crate::runtime::deploy_tmux_shim();
        }

        let toplevel_rx = if quake { ToplevelMonitor::start() } else { None };

        Self {
            config,
            hook_rx: RefCell::new(Some(hook_rx)),
            toplevel_rx: RefCell::new(toplevel_rx),
            socket_path,
            quake,
            _hook_server: hook_server,
            theme_provider: RefCell::new(None),
            managers: RefCell::new(Vec::new()),
            zoom_save_source: Rc::new(Cell::new(None)),
        }
    }

    pub fn set_theme_provider(&self, provider: gtk4::CssProvider) {
        *self.theme_provider.borrow_mut() = Some(provider);
    }

    pub fn register_manager(&self, manager: &Rc<RefCell<SessionManager>>) {
        let mut managers = self.managers.borrow_mut();
        managers.retain(|w| w.upgrade().is_some());
        managers.push(Rc::downgrade(manager));
    }

    pub fn adjust_zoom(&self, delta_steps: i32) {
        let current = self.config.borrow().zoom;
        self.set_zoom(config::step_zoom(current, delta_steps));
    }

    pub fn reset_zoom(&self) {
        self.set_zoom(config::DEFAULT_ZOOM);
    }

    pub fn set_zoom(&self, zoom: f64) {
        let next = config::clamp_zoom(zoom);

        let color_scheme = {
            let mut cfg = self.config.borrow_mut();
            if (cfg.zoom - next).abs() < f64::EPSILON {
                return;
            }
            cfg.zoom = next;
            cfg.color_scheme.clone()
        };

        if let Some(ref provider) = *self.theme_provider.borrow() {
            let scheme = theme::get_scheme(&color_scheme);
            provider.load_from_string(&theme::generate_css(scheme, next));
        }

        let mut managers = self.managers.borrow_mut();
        managers.retain(|weak| {
            if let Some(mgr) = weak.upgrade() {
                if let Ok(m) = mgr.try_borrow() {
                    m.set_font_scale(next);
                }
                true
            } else {
                false
            }
        });
        drop(managers);

        self.schedule_config_save();
    }

    fn schedule_config_save(&self) {
        if let Some(source_id) = self.zoom_save_source.take() {
            source_id.remove();
        }

        let config = self.config.clone();
        let save_source = self.zoom_save_source.clone();
        let source_id = glib::timeout_add_local_once(
            Duration::from_millis(ZOOM_SAVE_DEBOUNCE_MS),
            move || {
                save_source.set(None);
                config.borrow().save();
            },
        );

        self.zoom_save_source.set(Some(source_id));
    }

    /// Take the socket message receiver (first window claims it).
    pub fn take_hook_rx(&self) -> Option<mpsc::Receiver<SocketMessage>> {
        self.hook_rx.borrow_mut().take()
    }

    /// Take the toplevel event receiver (quake window claims it).
    pub fn take_toplevel_rx(&self) -> Option<mpsc::Receiver<ToplevelEvent>> {
        self.toplevel_rx.borrow_mut().take()
    }
}
