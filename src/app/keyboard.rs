use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{
    ApplicationWindow, EventControllerKey, EventControllerScroll, EventControllerScrollFlags,
    Overlay, gdk::Key, glib,
};

use crate::app_state::AppState;
use crate::notifications::NotificationStore;
use crate::session::manager::SessionManager;
use crate::sidebar::Sidebar;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZoomAction {
    In,
    Out,
    Reset,
}

fn match_zoom_shortcut(key: Key, ctrl: bool, shift: bool, alt: bool) -> Option<ZoomAction> {
    if !ctrl || alt {
        return None;
    }

    match key {
        Key::plus | Key::equal | Key::KP_Add | Key::KP_Equal => Some(ZoomAction::In),
        Key::minus | Key::KP_Subtract if !shift => Some(ZoomAction::Out),
        Key::_0 | Key::KP_0 if !shift => Some(ZoomAction::Reset),
        _ => None,
    }
}

/// Accumulate vertical scroll delta `dy` and return discrete zoom steps
/// (positive = zoom in, negative = zoom out).
///
/// Scrolling up in GTK produces negative `dy` (zoom in) and scrolling down
/// produces positive `dy` (zoom out).
fn accumulate_scroll_zoom(accumulator: &mut f64, dy: f64) -> i32 {
    if !dy.is_finite() || dy == 0.0 {
        return 0;
    }

    if (*accumulator > 0.0 && dy < 0.0) || (*accumulator < 0.0 && dy > 0.0) {
        *accumulator = 0.0;
    }

    *accumulator += dy;
    let whole = accumulator.trunc();
    if whole != 0.0 {
        *accumulator -= whole;
        -(whole as i32)
    } else {
        0
    }
}

#[allow(clippy::type_complexity)]
pub(crate) fn setup_keyboard_shortcuts(
    window: &ApplicationWindow,
    state: &Rc<AppState>,
    manager: &Rc<RefCell<SessionManager>>,
    sidebar: &Rc<Sidebar>,
    notification_store: &Rc<RefCell<NotificationStore>>,
    on_new_tab: Rc<dyn Fn()>,
    extra_handler: Option<Rc<dyn Fn(Key, bool, bool) -> Option<glib::Propagation>>>,
) {
    let key_controller = EventControllerKey::new();
    key_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);

    let state_for_keys = state.clone();
    let mgr = manager.clone();
    let notif_for_keys = notification_store.clone();
    let sidebar_for_keys = sidebar.clone();

    key_controller.connect_key_pressed(move |_, key, keycode, modifiers| {
        // Wrap the entire handler in catch_unwind to prevent aborting the process
        // if a RefCell borrow conflict (or any other panic) occurs inside a C callback.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ctrl = modifiers.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
        let shift = modifiers.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
        let alt = modifiers.contains(gtk4::gdk::ModifierType::ALT_MASK);

        // Translate keycode to the base (unshifted) keysym so Ctrl+Shift+. works
        // regardless of what shifted character the layout produces.
        let is_period_toggle = ctrl && shift && {
            gtk4::gdk::Display::default()
                .and_then(|d| d.translate_key(keycode, gtk4::gdk::ModifierType::empty(), 0))
                .is_some_and(|(k, _, _, _)| k == Key::period)
        };

        let number_keys = matches!(key, Key::_1 | Key::_2 | Key::_3 | Key::_4 | Key::_5 | Key::_6 | Key::_7 | Key::_8 | Key::_9);
        let zoom_action = match_zoom_shortcut(key, ctrl, shift, alt);

        #[allow(clippy::nonminimal_bool)]
        let is_our_shortcut = (ctrl && shift && matches!(key, Key::B | Key::C | Key::V | Key::T | Key::W | Key::N | Key::H | Key::E | Key::G | Key::O | Key::Page_Up | Key::Page_Down))
            || is_period_toggle
            || zoom_action.is_some()
            || (ctrl && !shift && matches!(key, Key::Page_Up | Key::Page_Down))
            || (ctrl && key == Key::Tab)
            || (alt && !ctrl && !shift && matches!(key, Key::h | Key::j | Key::k | Key::l | Key::Page_Up | Key::Page_Down))
            || (alt && !ctrl && shift && matches!(key, Key::Page_Up | Key::Page_Down))
            || (alt && ctrl && !shift && matches!(key, Key::Page_Up | Key::Page_Down))
            || ((alt || ctrl) && number_keys);

        if matches!(key, Key::Alt_L | Key::Alt_R) && !ctrl && !shift {
            sidebar_for_keys.show_tab_indices();
            return glib::Propagation::Proceed;
        }

        if !is_our_shortcut {
            return glib::Propagation::Proceed;
        }

        // Let the extra handler try first (for window-specific shortcuts like new window/group)
        if let Some(ref handler) = extra_handler
            && let Some(result) = handler(key, ctrl, shift) {
                return result;
        }

        if let Some(action) = zoom_action {
            match action {
                ZoomAction::In => state_for_keys.adjust_zoom(1),
                ZoomAction::Out => state_for_keys.adjust_zoom(-1),
                ZoomAction::Reset => state_for_keys.reset_zoom(),
            }
            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::C {
            if let Some(vt) = mgr.borrow().active_terminal_vte() {
                vt.copy_clipboard();
            }
            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::V {
            if let Some(vt) = mgr.borrow().active_terminal_vte() {
                vt.paste_clipboard();
            }
            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::T {
            on_new_tab();
            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::B {
            sidebar_for_keys.set_sidebar_collapsed(!sidebar_for_keys.is_sidebar_collapsed());
            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::O {
            if let Some(overlay) = sidebar_for_keys.container.ancestor(Overlay::static_type())
                .and_downcast::<Overlay>()
            {
                let mgr_overlay = mgr.clone();
                let mgr_cb = mgr.clone();
                let sid_cb = sidebar_for_keys.clone();
                let notif_cb = notif_for_keys.clone();
                super::dialogs::show_url_input_overlay(&overlay, &mgr_overlay, move |url| {
                    let result = mgr_cb.borrow_mut().create_browser_session(&url);

                    match result {
                        Ok(id) => {
                            super::wire_tab_lifecycle(&sid_cb, &mgr_cb, &notif_cb, &id);
                        },
                        Err(msg) => {
                            if let Some(ov) = sid_cb.container.ancestor(Overlay::static_type())
                                .and_downcast::<Overlay>()
                            {
                                super::dialogs::show_browser_error_overlay(&ov, &mgr_cb, &msg);
                            }
                        },
                    }
                });
            }
            return glib::Propagation::Stop;
        }

        if is_period_toggle {
            // Extract group_id into an owned String BEFORE the if-let so the
            // RefCell borrow is dropped before expand/collapse_group runs.
            // expand/collapse triggers on_group_expanded which re-borrows mgr,
            // so any lingering borrow here would cause a panic.
            let group_id = {
                let mgr_ref = mgr.borrow();
                mgr_ref.active_group_id().map(String::from)
            };

            if let Some(ref group_id) = group_id {
                if sidebar_for_keys.is_group_collapsed(group_id) {
                    sidebar_for_keys.expand_group(group_id);
                } else {
                    sidebar_for_keys.collapse_group(group_id);
                }
            }

            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::H {
            SessionManager::split_active_pane(&mgr, gtk4::Orientation::Horizontal);
            return glib::Propagation::Stop;
        }

        if ctrl && shift && key == Key::E {
            SessionManager::split_active_pane(&mgr, gtk4::Orientation::Vertical);
            return glib::Propagation::Stop;
        }

        if alt && !ctrl && !shift {
            use crate::terminal::Direction;
            let direction = match key {
                Key::h => Some(Direction::Left),
                Key::l => Some(Direction::Right),
                Key::k => Some(Direction::Up),
                Key::j => Some(Direction::Down),
                _ => None,
            };

            if let Some(dir) = direction {
                mgr.borrow_mut().navigate_pane(dir);
                return glib::Propagation::Stop;
            }
        }

        if ctrl && shift && key == Key::W {
            let should_destroy = mgr.borrow_mut().close_active_pane();

            if should_destroy {
                let active = mgr.borrow().active_id().map(|s| s.to_string());

                if let Some(id) = active {
                    mgr.borrow_mut().destroy_session(&id);
                }
            }

            return glib::Propagation::Stop;
        }

        if !ctrl && !shift && alt && matches!(key, Key::Page_Down | Key::Page_Up)
            || ctrl && !shift && !alt && matches!(key, Key::Page_Down | Key::Page_Up)
        {
            mgr.borrow_mut().switch_adjacent(key == Key::Page_Down);

            return glib::Propagation::Stop;
        }

        if alt && !ctrl && shift && matches!(key, Key::Page_Down | Key::Page_Up) {
            // Try notification cycling first; fall back to regular tab cycling
            let forward = key == Key::Page_Down;

            let had_notification = {
                let notifs = notif_for_keys.borrow();
                mgr.borrow_mut().switch_adjacent_with_notifications(&notifs, forward)
            };

            if !had_notification {
                mgr.borrow_mut().switch_adjacent(forward);
            }

            return glib::Propagation::Stop;
        }

        if ctrl && alt && !shift && matches!(key, Key::Page_Down | Key::Page_Up) {
            mgr.borrow_mut().switch_adjacent_group(key == Key::Page_Down);

            return glib::Propagation::Stop;
        }

        if ctrl && shift && !alt && matches!(key, Key::Page_Down | Key::Page_Up) {
            mgr.borrow_mut().switch_adjacent_running(key == Key::Page_Down);

            return glib::Propagation::Stop;
        }

        if alt || (ctrl && number_keys) {
            let tab_index = match key {
                Key::_1 => Some(0),
                Key::_2 => Some(1),
                Key::_3 => Some(2),
                Key::_4 => Some(3),
                Key::_5 => Some(4),
                Key::_6 => Some(5),
                Key::_7 => Some(6),
                Key::_8 => Some(7),
                Key::_9 => Some(8),
                _ => None,
            };

            if let Some(idx) = tab_index {
                mgr.borrow_mut().switch_to_visible_index(idx);

                return glib::Propagation::Stop;
            }
        }

        if ctrl && key == Key::Tab {
            mgr.borrow_mut().switch_adjacent(!shift);

            return glib::Propagation::Stop;
        }

            glib::Propagation::Proceed
        }));

        match result {
            Ok(propagation) => propagation,
            Err(panic_payload) => {
                eprintln!("seemux: panic in keyboard handler (suppressed to avoid abort)");

                if let Some(msg) = panic_payload.downcast_ref::<&str>() {
                    eprintln!("  message: {msg}");
                } else if let Some(msg) = panic_payload.downcast_ref::<String>() {
                    eprintln!("  message: {msg}");
                }

                glib::Propagation::Proceed
            }
        }
    });

    let sidebar_for_release = sidebar.clone();
    key_controller.connect_key_released(move |_, key, _, _| {
        if matches!(key, Key::Alt_L | Key::Alt_R) {
            sidebar_for_release.hide_tab_indices();
        }
    });

    window.add_controller(key_controller);
}

pub(crate) fn setup_zoom_scroll(window: &ApplicationWindow, state: &Rc<AppState>) {
    let scroll_controller = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
    scroll_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);

    let acc: Rc<Cell<f64>> = Rc::new(Cell::new(0.0));

    let state_for_scroll = state.clone();
    let acc_for_scroll = acc.clone();
    scroll_controller.connect_scroll(move |controller, _dx, dy| {
        let modifiers = controller.current_event_state();
        let ctrl = modifiers.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
        let alt = modifiers.contains(gtk4::gdk::ModifierType::ALT_MASK);

        if !ctrl || alt {
            acc_for_scroll.set(0.0);
            return glib::Propagation::Proceed;
        }

        let mut current = acc_for_scroll.get();
        let steps = accumulate_scroll_zoom(&mut current, dy);
        acc_for_scroll.set(current);

        if steps != 0 {
            state_for_scroll.adjust_zoom(steps);
        }

        glib::Propagation::Stop
    });

    let acc_for_end = acc.clone();
    scroll_controller.connect_scroll_end(move |_| {
        acc_for_end.set(0.0);
    });

    window.add_controller(scroll_controller);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_zoom_shortcut_recognizes_zoom_keys() {
        assert_eq!(match_zoom_shortcut(Key::equal, true, false, false), Some(ZoomAction::In));
        assert_eq!(match_zoom_shortcut(Key::plus, true, true, false), Some(ZoomAction::In));
        assert_eq!(match_zoom_shortcut(Key::plus, true, false, false), Some(ZoomAction::In));
        assert_eq!(match_zoom_shortcut(Key::KP_Add, true, false, false), Some(ZoomAction::In));
        assert_eq!(match_zoom_shortcut(Key::KP_Equal, true, false, false), Some(ZoomAction::In));

        assert_eq!(match_zoom_shortcut(Key::minus, true, false, false), Some(ZoomAction::Out));
        assert_eq!(match_zoom_shortcut(Key::KP_Subtract, true, false, false), Some(ZoomAction::Out));
        assert_eq!(match_zoom_shortcut(Key::underscore, true, true, false), None);
        assert_eq!(match_zoom_shortcut(Key::minus, true, true, false), None);

        assert_eq!(match_zoom_shortcut(Key::_0, true, false, false), Some(ZoomAction::Reset));
        assert_eq!(match_zoom_shortcut(Key::KP_0, true, false, false), Some(ZoomAction::Reset));
        assert_eq!(match_zoom_shortcut(Key::_0, true, true, false), None);

        // Requires Ctrl without Alt
        assert_eq!(match_zoom_shortcut(Key::equal, false, false, false), None);
        assert_eq!(match_zoom_shortcut(Key::equal, true, false, true), None);
        assert_eq!(match_zoom_shortcut(Key::minus, false, false, false), None);
        assert_eq!(match_zoom_shortcut(Key::_0, false, false, true), None);
    }

    #[test]
    fn accumulate_scroll_zoom_handles_discrete_and_smooth_scroll() {
        let mut acc = 0.0;
        assert_eq!(accumulate_scroll_zoom(&mut acc, -1.0), 1);
        assert_eq!(acc, 0.0);
        assert_eq!(accumulate_scroll_zoom(&mut acc, 1.0), -1);
        assert_eq!(acc, 0.0);

        // Smooth touchpad scroll up accumulates until threshold 1.0
        assert_eq!(accumulate_scroll_zoom(&mut acc, -0.4), 0);
        assert_eq!(accumulate_scroll_zoom(&mut acc, -0.4), 0);
        assert_eq!(accumulate_scroll_zoom(&mut acc, -0.4), 1);
        assert!((acc - (-0.2)).abs() < 1e-9);

        // Reversing direction clears residual momentum
        assert_eq!(accumulate_scroll_zoom(&mut acc, 0.5), 0);
        assert!((acc - 0.5).abs() < 1e-9);
        assert_eq!(accumulate_scroll_zoom(&mut acc, 0.5), -1);
        assert_eq!(acc, 0.0);

        // Non-finite values are ignored
        assert_eq!(accumulate_scroll_zoom(&mut acc, f64::NAN), 0);
        assert_eq!(accumulate_scroll_zoom(&mut acc, 0.0), 0);
    }
}
