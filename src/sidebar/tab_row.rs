use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::gio;
use gtk4::{Box as GtkBox, Button, EventControllerMotion, GestureClick, Label, Orientation, PopoverMenu, Widget};
use gtk4::gdk;
use gtk4::glib;
use gtk4::glib::clone;

use crate::session::SessionStatus;

pub struct TabRow {
    container: GtkBox,
    #[allow(dead_code)]
    active_indicator: GtkBox,
    #[allow(dead_code)]
    content: GtkBox,
    folder_icon: Label,
    title_label: Label,
    subtitle_label: Label,
    branch_label: Label,
    pr_label: Label,
    status_label: Label,
    preview_label: Label,
    badge_label: Label,
    index_label: Label,
    close_btn: Button,
    pr_url: Rc<RefCell<Option<String>>>,
    peeking: Cell<bool>,
    status: Cell<SessionStatus>,
    badge_count: Cell<u32>,
}

impl TabRow {
    pub fn new(id: &str, title: &str) -> Self {
        let container = GtkBox::new(Orientation::Horizontal, 6);
        container.add_css_class("tab-row");
        container.set_widget_name(id);
        container.set_cursor_from_name(Some("pointer"));

        // Left rail active indicator
        let active_indicator = GtkBox::new(Orientation::Vertical, 0);
        active_indicator.add_css_class("active-indicator");
        active_indicator.set_valign(gtk4::Align::Fill);

        // Content area (title + status + preview stacked vertically)
        let content = GtkBox::new(Orientation::Vertical, 1);
        content.set_hexpand(true);

        let folder_icon = Label::new(Some("\u{f07b}"));
        folder_icon.add_css_class("tab-folder-icon");
        folder_icon.set_visible(false);

        let title_label = Label::new(Some(title));
        title_label.add_css_class("tab-title");
        title_label.set_xalign(0.0);
        title_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        title_label.set_tooltip_text(Some(title));

        let title_row = GtkBox::new(Orientation::Horizontal, 4);
        title_row.append(&folder_icon);
        title_row.append(&title_label);

        let status_label = Label::new(None);
        status_label.add_css_class("status-pill");
        status_label.set_xalign(0.0);
        status_label.set_visible(false);

        let preview_label = Label::new(None);
        preview_label.add_css_class("tab-notification-preview");
        preview_label.set_xalign(0.0);
        preview_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        preview_label.set_max_width_chars(25);
        preview_label.set_visible(false);

        let subtitle_label = Label::new(None);
        subtitle_label.add_css_class("tab-subtitle");
        subtitle_label.set_xalign(0.0);
        subtitle_label.set_ellipsize(gtk4::pango::EllipsizeMode::Start);
        subtitle_label.set_max_width_chars(30);
        subtitle_label.set_visible(false);

        let branch_label = Label::new(None);
        branch_label.add_css_class("tab-branch");
        branch_label.set_xalign(0.0);
        branch_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        branch_label.set_visible(false);

        let pr_label = Label::new(None);
        pr_label.add_css_class("tab-pr");
        pr_label.set_visible(false);

        let pr_url: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

        let pr_gesture = GestureClick::new();
        pr_gesture.set_button(1);

        pr_gesture.connect_pressed(clone!(
            #[strong] pr_url,
            move |gesture, _n_press, _x, _y| {
                if !gesture.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                    gesture.set_state(gtk4::EventSequenceState::Denied);
                    return;
                }

                let url = pr_url.borrow();
                let Some(url) = url.as_deref() else {
                    gesture.set_state(gtk4::EventSequenceState::Denied);
                    return;
                };

                gesture.set_state(gtk4::EventSequenceState::Claimed);

                if let Some(widget) = gesture.widget() {
                    let _ = widget.activate_action("win.open-url", Some(&url.to_variant()));
                }
            }
        ));

        pr_label.add_controller(pr_gesture);

        let pr_motion = EventControllerMotion::new();

        pr_motion.connect_motion(clone!(
            #[weak] pr_label,
            move |controller, _x, _y| {
                if controller.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                    pr_label.add_css_class("tab-pr--ctrl-hover");
                } else {
                    pr_label.remove_css_class("tab-pr--ctrl-hover");
                }
            }
        ));

        pr_motion.connect_leave(clone!(
            #[weak] pr_label,
            move |_controller| {
                pr_label.remove_css_class("tab-pr--ctrl-hover");
            }
        ));

        pr_label.add_controller(pr_motion);

        let branch_row = GtkBox::new(Orientation::Horizontal, 4);
        branch_row.append(&branch_label);
        branch_row.append(&pr_label);

        content.append(&title_row);
        content.append(&subtitle_label);
        content.append(&branch_row);
        content.append(&status_label);
        content.append(&preview_label);

        // Badge (notification count)
        let badge_label = Label::new(None);
        badge_label.add_css_class("notification-badge");
        badge_label.set_visible(false);
        badge_label.set_valign(gtk4::Align::Center);

        // Tab index overlay (shown when Alt is held)
        let index_label = Label::new(None);
        index_label.add_css_class("tab-index");
        index_label.set_visible(false);
        index_label.set_valign(gtk4::Align::Center);

        // Close button
        let close_btn = Button::with_label("\u{00d7}");
        close_btn.add_css_class("tab-close-btn");
        close_btn.set_valign(gtk4::Align::Center);

        container.append(&active_indicator);
        container.append(&content);
        container.append(&badge_label);
        container.append(&index_label);
        container.append(&close_btn);

        Self {
            container,
            active_indicator,
            content,
            folder_icon,
            title_label,
            subtitle_label,
            branch_label,
            pr_label,
            status_label,
            preview_label,
            badge_label,
            index_label,
            close_btn,
            pr_url,
            peeking: Cell::new(false),
            status: Cell::new(SessionStatus::Idle),
            badge_count: Cell::new(0),
        }
    }

    pub fn widget(&self) -> &Widget {
        self.container.upcast_ref()
    }

    pub fn set_active(&self, active: bool) {
        if active {
            self.container.add_css_class("active");
        } else {
            self.container.remove_css_class("active");
        }
    }

    pub fn is_peeking(&self) -> bool {
        self.peeking.get()
    }

    pub fn set_peeking(&self, val: bool) {
        self.peeking.set(val);
    }

    pub fn is_active(&self) -> bool {
        self.container.has_css_class("active")
    }

    pub fn set_title(&self, title: &str) {
        self.title_label.set_text(title);
        self.title_label.set_tooltip_text(Some(title));
        self.folder_icon.set_visible(false);
    }

    pub fn set_subtitle(&self, text: &str) {
        self.subtitle_label.set_text(text);
        self.subtitle_label.set_tooltip_text(Some(text));
        self.subtitle_label.set_visible(true);
    }

    pub fn update_cwd(&self, folder_name: &str, display_path: &str) {
        self.title_label.set_text(folder_name);
        self.title_label.set_tooltip_text(Some(display_path));
        self.folder_icon.set_text("\u{f07b}");
        self.folder_icon.set_visible(true);

        self.subtitle_label.set_text(display_path);
        self.subtitle_label.set_tooltip_text(Some(display_path));
        self.subtitle_label.set_visible(true);
    }

    pub fn set_browser_display(&self, title: &str, url: &str) {
        self.folder_icon.set_text("\u{f0ac}");
        self.folder_icon.set_visible(true);
        self.title_label.set_text(title);
        self.title_label.set_tooltip_text(Some(title));
        self.subtitle_label.set_text(url);
        self.subtitle_label.set_tooltip_text(Some(url));
        self.subtitle_label.set_visible(true);
        self.branch_label.set_visible(false);
        self.pr_label.set_visible(false);
    }

    pub fn set_branch(&self, branch: Option<&str>) {
        match branch {
            Some(b) if !b.is_empty() => {
                self.branch_label.set_text(&format!("\u{e0a0} {b}")); // git branch icon
                self.branch_label.set_tooltip_text(Some(b));
                self.branch_label.set_visible(true);
            }
            _ => {
                self.branch_label.set_tooltip_text(None);
                self.branch_label.set_visible(false);
                self.pr_label.set_visible(false);
            }
        }
    }

    pub fn set_pr(&self, pr: Option<(&str, &str)>) {
        match pr {
            Some((number, url)) => {
                self.pr_label.set_text(&format!("\u{2014} PR#{number}"));
                self.pr_label.set_tooltip_text(Some(url));
                *self.pr_url.borrow_mut() = Some(url.to_string());
                self.pr_label.set_visible(true);
            }
            None => {
                self.pr_label.set_tooltip_text(None);
                *self.pr_url.borrow_mut() = None;
                self.pr_label.set_visible(false);
            }
        }
    }

    pub fn set_badge_count(&self, count: u32) {
        self.badge_count.set(count);

        if count > 0 {
            self.badge_label.set_text(&count.to_string());
            self.badge_label.set_visible(true);
        } else {
            self.badge_label.set_visible(false);
        }
    }

    pub fn has_badge(&self) -> bool {
        self.badge_label.is_visible()
    }

    pub fn set_index_visible(&self, index: Option<u32>) {
        match index {
            Some(i) if i <= 9 => {
                self.index_label.set_text(&i.to_string());
                self.index_label.set_visible(true);
                self.close_btn.set_visible(false);
            }
            _ => {
                self.index_label.set_visible(false);
                self.close_btn.set_visible(true);
            }
        }
    }

    pub fn set_notification_preview(&self, text: Option<&str>) {
        match text {
            Some(t) if !t.is_empty() => {
                self.preview_label.set_text(t);
                self.preview_label.set_visible(true);
            }
            _ => {
                self.preview_label.set_visible(false);
            }
        }
    }

    pub fn status(&self) -> SessionStatus {
        self.status.get()
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.status.get(), SessionStatus::Idle | SessionStatus::Exited)
    }

    pub fn should_peek(&self) -> bool {
        self.is_active() || self.has_badge() || self.is_running()
    }

    pub fn set_status(&self, status: &SessionStatus) {
        self.status.set(*status);
        for class in &[
            "status-pill--idle",
            "status-pill--running",
            "status-pill--needs-input",
            "status-pill--completed",
            "status-pill--error",
        ] {
            self.status_label.remove_css_class(class);
        }

        match status {
            SessionStatus::Idle | SessionStatus::Exited => {
                self.status_label.set_visible(false);
            }
            _ => {
                self.status_label.set_text(status.label());
                self.status_label.add_css_class(status.css_class());
                self.status_label.set_visible(true);
            }
        }
    }

    pub fn setup_drag_source(&self, dragging_id: Rc<RefCell<String>>, on_drag_end: Rc<dyn Fn()>) {
        let drag_source = gtk4::DragSource::new();
        drag_source.set_actions(gdk::DragAction::MOVE);

        let grab_offset = Rc::new(Cell::new((0, 0)));

        let container = self.container.clone();
        let dragging_prepare = dragging_id.clone();
        let grab_prepare = grab_offset.clone();
        drag_source.connect_prepare(move |_source, x, y| {
            grab_prepare.set((x as i32, y as i32));
            let session_id = container.widget_name().to_string();
            *dragging_prepare.borrow_mut() = session_id.clone();
            Some(gdk::ContentProvider::for_value(&session_id.to_value()))
        });

        let container = self.container.clone();
        let grab_begin = grab_offset.clone();
        drag_source.connect_drag_begin(move |source, _drag| {
            let paintable = gtk4::WidgetPaintable::new(Some(&container));
            let (gx, gy) = grab_begin.get();
            source.set_icon(Some(&paintable), gx, gy);
            container.add_css_class("dragging");
        });

        let container = self.container.clone();
        let dragging_end = dragging_id.clone();
        drag_source.connect_drag_end(move |_source, _drag, _delete_data| {
            container.remove_css_class("dragging");
            dragging_end.borrow_mut().clear();
            on_drag_end();
        });

        self.container.add_controller(drag_source);
    }

    /// Set up a drop target that shows a top/bottom insertion line based on pointer Y
    /// and reports drops as `(dragged_session_id, this_session_id, drop_before)`.
    pub fn setup_drop_target<H, F>(
        &self,
        dragging_id: Rc<RefCell<String>>,
        on_hover: H,
        on_drop: F,
    ) where
        H: Fn(&str, bool) + 'static,
        F: Fn(String, String, bool) -> bool + 'static,
    {
        let drop_target = gtk4::DropTarget::new(glib::GString::static_type(), gdk::DragAction::MOVE);
        let on_hover = Rc::new(on_hover);

        let container = self.container.clone();
        let dragging_motion = dragging_id.clone();
        let on_hover_motion = on_hover.clone();
        drop_target.connect_motion(move |_target, _x, y| {
            let dragged = dragging_motion.borrow();

            // Guard: reject group drags so they propagate to the group container's drop target
            if dragged.is_empty() {
                return gdk::DragAction::empty();
            }

            let target_id = container.widget_name();
            on_hover_motion(target_id.as_str(), true);

            let height = container.height() as f64;
            let drop_before = height > 0.0 && y < height / 2.0;

            let is_noop = is_row_drop_noop(&container, dragged.as_str(), drop_before);
            if is_noop {
                container.remove_css_class("drop-before");
                container.remove_css_class("drop-after");
                return gdk::DragAction::MOVE;
            }

            if drop_before {
                container.add_css_class("drop-before");
                container.remove_css_class("drop-after");
            } else {
                container.add_css_class("drop-after");
                container.remove_css_class("drop-before");
            }

            gdk::DragAction::MOVE
        });

        let container = self.container.clone();
        let on_hover_leave = on_hover.clone();
        drop_target.connect_leave(move |_target| {
            container.remove_css_class("drop-before");
            container.remove_css_class("drop-after");
            let target_id = container.widget_name();
            on_hover_leave(target_id.as_str(), false);
        });

        let container = self.container.clone();
        let on_drop = Rc::new(on_drop);
        let on_hover_drop = on_hover;
        drop_target.connect_drop(move |_target, value, _x, y| {
            container.remove_css_class("drop-before");
            container.remove_css_class("drop-after");

            let Ok(session_id) = value.get::<glib::GString>() else { return false };
            let target_id = container.widget_name().to_string();
            on_hover_drop(&target_id, false);

            let height = container.height() as f64;
            let drop_before = height > 0.0 && y < height / 2.0;

            if is_row_drop_noop(&container, session_id.as_str(), drop_before) {
                return false;
            }

            on_drop(session_id.to_string(), target_id, drop_before)
        });

        self.container.add_controller(drop_target);
    }

    pub fn connect_close<F: Fn() + 'static>(&self, f: F) {
        // Use GestureClick instead of connect_clicked so we can claim the event
        // on press, preventing the click from reaching the parent container's
        // tab-switch GestureClick.
        let gesture = GestureClick::new();
        gesture.set_button(1);
        gesture.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk4::EventSequenceState::Claimed);
        });
        gesture.connect_released(move |_, _, _, _| {
            f();
        });
        self.close_btn.add_controller(gesture);
    }

    /// Set up right-click context menu with Close, Close Others.
    pub fn setup_context_menu(&self, session_id: &str) {
        let menu = gio::Menu::new();
        menu.append(Some("Close"), Some(&format!("win.tab-close('{session_id}')")));
        menu.append(Some("Close Others"), Some(&format!("win.tab-close-others('{session_id}')")));

        let popover = PopoverMenu::from_model(Some(&menu));
        popover.set_parent(&self.container);
        popover.set_has_arrow(false);

        let gesture = GestureClick::new();
        gesture.set_button(3);

        gesture.connect_released(move |gesture, _n_press, x, y| {
            gesture.set_state(gtk4::EventSequenceState::Claimed);
            popover.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        });

        self.container.add_controller(gesture);
    }

}

/// Returns true if dropping `dragged_id` before/after `container` would leave
/// it in the exact same visual position (self, or adjacent sibling on that side).
fn is_row_drop_noop(container: &GtkBox, dragged_id: &str, drop_before: bool) -> bool {
    if container.widget_name().as_str() == dragged_id {
        return true;
    }

    let adjacent = if drop_before {
        container.parent().and_then(|p| p.prev_sibling())
    } else {
        container.parent().and_then(|p| p.next_sibling())
    };

    adjacent
        .and_then(|sib| sib.first_child())
        .is_some_and(|child| child.widget_name().as_str() == dragged_id)
}
