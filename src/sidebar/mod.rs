pub mod collapsed_bar;
pub mod tab_group;
pub mod tab_row;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{self, Box as GtkBox, Button, Label, ListBox, Orientation, ScrolledWindow, SelectionMode};
use gtk4::gdk;
use gtk4::glib;

use crate::session::{Session, DEFAULT_GROUP};
use crate::theme::ColorScheme;
use collapsed_bar::{CollapsedBar, COLLAPSED_WIDTH};
use tab_group::TabGroupWidget;
use tab_row::TabRow;

const EXPANDED_MIN_WIDTH: i32 = 120;

pub struct Sidebar {
    pub container: GtkBox,
    content: GtkBox,
    scroll: ScrolledWindow,

    // Default group (no header, just a ListBox at the top)
    default_list: ListBox,
    default_add_btn: Button,

    // Named groups
    groups: Rc<RefCell<Vec<GroupEntry>>>,
    group_widgets: Rc<RefCell<HashMap<String, Rc<TabGroupWidget>>>>,
    new_group_btn: Button,

    // All tab rows indexed by session ID
    rows: Rc<RefCell<HashMap<String, (TabRow, String)>>>, // session_id -> (row, group_id)

    // Shared state: session ID of the currently dragged tab (empty when not dragging)
    dragging_id: Rc<RefCell<String>>,

    // Shared state: group ID of the currently dragged group (empty when not dragging)
    dragging_group_id: Rc<RefCell<String>>,

    // "Groups" section header — stored so it can be used as a drop target for position 0
    groups_header: Label,

    // Callback when a tab is moved/reordered via drag-and-drop
    #[allow(clippy::type_complexity)]
    on_tab_moved: Rc<RefCell<Option<Box<dyn Fn(String, String, i32)>>>>, // (session_id, group_id, position)

    // Sidebar collapse state
    header_row: GtkBox,
    collapsed: Rc<Cell<bool>>,
    collapsed_bar: CollapsedBar,
    pub(crate) expanded_width: Cell<i32>,
    #[allow(clippy::type_complexity)]
    on_collapse_changed: Rc<RefCell<Option<Box<dyn Fn(bool)>>>>,
    #[allow(clippy::type_complexity)]
    on_group_visibility_changed: Rc<RefCell<Option<Box<dyn Fn()>>>>,
    #[allow(clippy::type_complexity)]
    on_group_expanded: Rc<RefCell<Option<Box<dyn Fn(&str)>>>>,
}

struct GroupEntry {
    id: String,
    name: String,
}

/// Where a newly registered group lands in the sidebar's group list.
#[derive(Debug, PartialEq)]
pub enum GroupPlacement {
    /// Append after all existing groups (manual creation, session restore).
    End,
    /// Insert as the first named group (index 0).
    First,
    /// Insert immediately after the group with the given ID.
    After(String),
}

impl Sidebar {
    pub fn new(scheme: &'static ColorScheme) -> Self {
        let container = GtkBox::new(Orientation::Vertical, 0);
        container.add_css_class("sidebar");
        container.set_width_request(EXPANDED_MIN_WIDTH);

        // Header row: "Sessions" label (hidden when collapsed)
        let header_row = GtkBox::new(Orientation::Horizontal, 4);
        header_row.add_css_class("sidebar-header-row");

        let sessions_header = Label::new(Some("Sessions"));
        sessions_header.add_css_class("sidebar-section-title");
        sessions_header.set_xalign(0.0);
        sessions_header.set_hexpand(true);

        header_row.append(&sessions_header);

        let scroll = ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);

        let content = GtkBox::new(Orientation::Vertical, 0);

        // Default group: just a ListBox + add button
        let default_list = ListBox::new();
        default_list.set_selection_mode(SelectionMode::None);
        default_list.set_size_request(-1, 36);

        let placeholder = Label::new(Some("No tabs yet"));
        placeholder.add_css_class("dim-label");
        placeholder.set_margin_top(8);
        placeholder.set_margin_bottom(8);
        default_list.set_placeholder(Some(&placeholder));

        let default_add_btn = Button::new();
        default_add_btn.set_label("+ Add tab");
        default_add_btn.add_css_class("sidebar-action-btn");

        // New Group button
        let new_group_btn = Button::new();
        new_group_btn.set_label("+ New Group");
        new_group_btn.add_css_class("sidebar-action-btn");

        let groups_header = Label::new(Some("Groups"));
        groups_header.add_css_class("sidebar-section-title");
        groups_header.set_xalign(0.0);

        content.append(&default_list);
        content.append(&default_add_btn);
        content.append(&groups_header);
        content.append(&new_group_btn);

        scroll.set_child(Some(&content));

        // Collapsed bar
        let collapsed_bar = CollapsedBar::new(scheme);

        container.append(&header_row);
        container.append(&scroll);
        container.append(&collapsed_bar.container);

        #[allow(clippy::type_complexity)]
        let on_tab_moved: Rc<RefCell<Option<Box<dyn Fn(String, String, i32)>>>> =
            Rc::new(RefCell::new(None));

        let collapsed = Rc::new(Cell::new(false));

        let sidebar = Self {
            container,
            content,
            scroll,
            default_list: default_list.clone(),
            default_add_btn,
            groups: Rc::new(RefCell::new(Vec::new())),
            group_widgets: Rc::new(RefCell::new(HashMap::new())),
            new_group_btn,
            rows: Rc::new(RefCell::new(HashMap::new())),
            dragging_id: Rc::new(RefCell::new(String::new())),
            dragging_group_id: Rc::new(RefCell::new(String::new())),
            groups_header,
            on_tab_moved,
            header_row,
            collapsed: collapsed.clone(),
            collapsed_bar,
            expanded_width: Cell::new(0), // set by wire_sidebar_collapse
            on_collapse_changed: Rc::new(RefCell::new(None)),
            on_group_visibility_changed: Rc::new(RefCell::new(None)),
            on_group_expanded: Rc::new(RefCell::new(None)),
        };

        sidebar.setup_header_drop_target(&sessions_header, DEFAULT_GROUP);
        sidebar.setup_list_fallback_drop_target(&default_list, DEFAULT_GROUP);
        sidebar.setup_groups_header_drop_target();
        sidebar
    }

    pub fn set_on_tab_moved<F: Fn(String, String, i32) + 'static>(&self, f: F) {
        *self.on_tab_moved.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_on_collapse_changed<F: Fn(bool) + 'static>(&self, f: F) {
        *self.on_collapse_changed.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_on_group_visibility_changed<F: Fn() + 'static>(&self, f: F) {
        *self.on_group_visibility_changed.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_on_group_expanded<F: Fn(&str) + 'static>(&self, f: F) {
        *self.on_group_expanded.borrow_mut() = Some(Box::new(f));
    }

    pub fn collapsed_bar(&self) -> &CollapsedBar {
        &self.collapsed_bar
    }

    pub fn is_sidebar_collapsed(&self) -> bool {
        self.collapsed.get()
    }

    /// Return the effective sidebar width: the expanded width when collapsed,
    /// or the current width request when expanded. Used by persistence.
    pub fn effective_sidebar_width(&self, paned: &gtk4::Paned) -> i32 {
        if self.collapsed.get() {
            self.expanded_width.get()
        } else {
            paned.position()
        }
    }

    pub fn set_sidebar_collapsed(&self, collapsed: bool) {
        if self.collapsed.get() == collapsed {
            return;
        }

        self.collapsed.set(collapsed);

        if collapsed {
            self.refresh_collapsed_bar();

            self.header_row.set_visible(false);
            self.scroll.set_visible(false);
            self.collapsed_bar.container.set_visible(true);
            self.container.set_width_request(COLLAPSED_WIDTH);
        } else {
            self.header_row.set_visible(true);
            self.scroll.set_visible(true);
            self.collapsed_bar.container.set_visible(false);
            self.container.set_width_request(EXPANDED_MIN_WIDTH);
        }

        if let Some(ref callback) = *self.on_collapse_changed.borrow() {
            callback(collapsed);
        }
    }

    /// Gather (session_id, status, is_active) for visible tabs in order.
    fn gather_dot_data(&self) -> Vec<(String, crate::session::SessionStatus, bool)> {
        let ordered = self.ordered_visible_session_ids();
        let rows = self.rows.borrow();

        ordered.iter().filter_map(|id| {
            rows.get(id).map(|(row, _)| {
                (id.clone(), row.status(), row.is_active())
            })
        }).collect()
    }

    /// Refresh the collapsed bar if the sidebar is currently collapsed.
    /// Called when tab group visibility changes while sidebar is collapsed.
    pub fn refresh_collapsed_bar(&self) {
        if !self.collapsed.get() {
            return;
        }

        let sessions = self.gather_dot_data();
        self.collapsed_bar.rebuild(&sessions);
    }

    fn list_for_group(&self, group_id: &str) -> Option<ListBox> {
        if group_id == DEFAULT_GROUP {
            return Some(self.default_list.clone());
        }

        self.group_widgets.borrow().get(group_id).map(|gw| gw.list_box.clone())
    }

    /// Drop target on the group header — inserts at the first position in the group.
    /// Also serves as the drop zone for collapsed or empty groups.
    fn setup_header_drop_target(&self, widget: &impl IsA<gtk4::Widget>, group_id: &str) {
        let drop_target = gtk4::DropTarget::new(glib::GString::static_type(), gdk::DragAction::MOVE);

        let group_widgets_enter = self.group_widgets.clone();
        let default_list_enter = self.default_list.clone();
        let target_group_enter = group_id.to_string();
        let dragging_enter = self.dragging_id.clone();

        drop_target.connect_enter(move |_target, _x, _y| {
            let dragged = dragging_enter.borrow();

            let list = if target_group_enter == DEFAULT_GROUP {
                Some(default_list_enter.clone())
            } else {
                group_widgets_enter.borrow().get(&target_group_enter).map(|gw| gw.list_box.clone())
            };

            if let Some(list) = list {
                // Find the first non-dragged row to show the indicator on
                let mut idx = 0;

                while let Some(row) = list.row_at_index(idx) {
                    if let Some(child) = row.child()
                        && child.widget_name().as_str() != dragged.as_str() {
                            child.add_css_class("drop-before");
                            break;
                        }
                    idx += 1;
                }
            }

            gdk::DragAction::MOVE
        });

        let group_widgets_leave = self.group_widgets.clone();
        let default_list_leave = self.default_list.clone();
        let target_group_leave = group_id.to_string();

        drop_target.connect_leave(move |_target| {
            let list = if target_group_leave == DEFAULT_GROUP {
                Some(default_list_leave.clone())
            } else {
                group_widgets_leave.borrow().get(&target_group_leave).map(|gw| gw.list_box.clone())
            };

            if let Some(list) = list {
                let mut idx = 0;

                while let Some(row) = list.row_at_index(idx) {
                    if let Some(child) = row.child() {
                        child.remove_css_class("drop-before");
                    }
                    idx += 1;
                }
            }
        });

        let rows = self.rows.clone();
        let group_widgets = self.group_widgets.clone();
        let default_list = self.default_list.clone();
        let target_group = group_id.to_string();
        let on_moved = self.on_tab_moved.clone();

        drop_target.connect_drop(move |_target, value, _x, _y| {
            let Ok(session_id) = value.get::<glib::GString>() else { return false };
            let session_id = session_id.to_string();

            let mut rows_ref = rows.borrow_mut();
            let Some((row, current_group)) = rows_ref.get_mut(&session_id) else { return false };

            // Remove from old ListBox
            if let Some(parent) = row.widget().parent() {
                let old_list = if *current_group == DEFAULT_GROUP {
                    Some(default_list.clone())
                } else {
                    group_widgets.borrow().get(current_group.as_str()).map(|gw| gw.list_box.clone())
                };

                if let Some(list) = old_list {
                    list.remove(&parent);
                }
            }

            // Insert at first position in target ListBox
            let new_list = if target_group == DEFAULT_GROUP {
                Some(default_list.clone())
            } else {
                group_widgets.borrow().get(target_group.as_str()).map(|gw| gw.list_box.clone())
            };

            if let Some(list) = new_list {
                list.insert(row.widget(), 0);
            }

            *current_group = target_group.clone();
            drop(rows_ref);

            // Expand target group if collapsed — must run after dropping the rows
            // borrow because on_toggle re-borrows rows.
            if target_group != DEFAULT_GROUP
                && let Some(gw) = group_widgets.borrow().get(target_group.as_str()) {
                    gw.expand();
                }

            if let Some(ref callback) = *on_moved.borrow() {
                callback(session_id, target_group.clone(), 0);
            }

            true
        });

        widget.as_ref().add_controller(drop_target);
    }

    /// Fallback drop target on a ListBox — catches drops below all rows (appends to end).
    /// Shows a highlight when the list is empty so the drop zone is visible.
    fn setup_list_fallback_drop_target(&self, list: &ListBox, group_id: &str) {
        let drop_target = gtk4::DropTarget::new(glib::GString::static_type(), gdk::DragAction::MOVE);

        let list_ref = list.clone();
        drop_target.connect_enter(move |_target, _x, _y| {
            if list_ref.row_at_index(0).is_none() {
                list_ref.add_css_class("drop-target-highlight");
            }
            gdk::DragAction::MOVE
        });

        let list_ref = list.clone();
        drop_target.connect_leave(move |_target| {
            list_ref.remove_css_class("drop-target-highlight");
        });

        let rows = self.rows.clone();
        let group_widgets = self.group_widgets.clone();
        let default_list = self.default_list.clone();
        let target_group = group_id.to_string();
        let on_moved = self.on_tab_moved.clone();

        drop_target.connect_drop(move |_target, value, _x, _y| {
            let Ok(session_id) = value.get::<glib::GString>() else { return false };
            let session_id = session_id.to_string();

            let mut rows_ref = rows.borrow_mut();
            let Some((row, current_group)) = rows_ref.get_mut(&session_id) else { return false };

            // Remove from old ListBox
            if let Some(parent) = row.widget().parent() {
                let old_list = if *current_group == DEFAULT_GROUP {
                    Some(default_list.clone())
                } else {
                    group_widgets.borrow().get(current_group.as_str()).map(|gw| gw.list_box.clone())
                };

                if let Some(list) = old_list {
                    list.remove(&parent);
                }
            }

            // Append to target ListBox
            let new_list = if target_group == DEFAULT_GROUP {
                Some(default_list.clone())
            } else {
                group_widgets.borrow().get(target_group.as_str()).map(|gw| gw.list_box.clone())
            };

            if let Some(list) = new_list {
                list.append(row.widget());
            }

            *current_group = target_group.clone();
            drop(rows_ref);

            // Expand target group if collapsed — must run after dropping the rows
            // borrow because on_toggle re-borrows rows.
            if target_group != DEFAULT_GROUP
                && let Some(gw) = group_widgets.borrow().get(target_group.as_str()) {
                    gw.expand();
                }

            if let Some(ref callback) = *on_moved.borrow() {
                callback(session_id, target_group.clone(), -1);
            }

            true
        });

        list.add_controller(drop_target);
    }

    /// Drop target on the "Groups" section header — moves dragged group to first position.
    fn setup_groups_header_drop_target(&self) {
        let drop_target = gtk4::DropTarget::new(glib::Variant::static_type(), gdk::DragAction::MOVE);

        let dragging_enter = self.dragging_group_id.clone();
        let group_widgets_enter = self.group_widgets.clone();
        let groups_enter = self.groups.clone();

        drop_target.connect_enter(move |_target, _x, _y| {
            let dragged = dragging_enter.borrow();

            if dragged.is_empty() {
                return gdk::DragAction::MOVE;
            }

            // Show drop-before on the first non-dragged group
            for entry in groups_enter.borrow().iter() {
                if entry.id != *dragged
                    && let Some(gw) = group_widgets_enter.borrow().get(&entry.id) {
                        gw.container.add_css_class("drop-before-group");
                        break;
                    }
            }

            gdk::DragAction::MOVE
        });

        let group_widgets_leave = self.group_widgets.clone();

        drop_target.connect_leave(move |_target| {
            for gw in group_widgets_leave.borrow().values() {
                gw.container.remove_css_class("drop-before-group");
            }
        });

        let content = self.content.clone();
        let groups_header = self.groups_header.clone();
        let groups = self.groups.clone();
        let group_widgets = self.group_widgets.clone();

        drop_target.connect_drop(move |_target, value, _x, _y| {
            let Ok(variant) = value.get::<glib::Variant>() else { return false };
            let Some(group_id) = variant.get::<String>() else { return false };

            // Already first group — no-op
            let groups_ref = groups.borrow();
            if groups_ref.first().is_some_and(|g| g.id == group_id) {
                return false;
            }
            drop(groups_ref);

            // Reorder GTK widget: move after groups_header
            if let Some(gw) = group_widgets.borrow().get(&group_id) {
                content.reorder_child_after(gw.widget(), Some(groups_header.upcast_ref::<gtk4::Widget>()));
            }

            // Reorder groups Vec: move to index 0
            let mut groups_ref = groups.borrow_mut();
            if let Some(idx) = groups_ref.iter().position(|g| g.id == group_id) {
                let entry = groups_ref.remove(idx);
                groups_ref.insert(0, entry);
            }

            true
        });

        self.groups_header.add_controller(drop_target);
    }

    /// Per-group drop target — determines exact insertion position among groups.
    fn setup_group_drop_target(&self, group_id: &str) {
        let content = self.content.clone();
        let groups = self.groups.clone();
        let group_widgets = self.group_widgets.clone();

        let gw = self.group_widgets.borrow();
        let Some(target_widget) = gw.get(group_id) else { return };

        target_widget.setup_drop_target(self.dragging_group_id.clone(), move |dragged_id, target_id| {
            // Reorder GTK widget: move dragged after target
            let widgets = group_widgets.borrow();
            let Some(dragged_widget) = widgets.get(&dragged_id) else { return };
            let Some(target_widget) = widgets.get(&target_id) else { return };

            content.reorder_child_after(dragged_widget.widget(), Some(target_widget.widget()));
            drop(widgets);

            // Reorder groups Vec
            let mut groups_ref = groups.borrow_mut();
            let Some(dragged_idx) = groups_ref.iter().position(|g| g.id == dragged_id) else { return };
            let entry = groups_ref.remove(dragged_idx);

            let target_idx = groups_ref.iter().position(|g| g.id == target_id)
                .map(|i| i + 1)
                .unwrap_or(groups_ref.len());

            groups_ref.insert(target_idx, entry);
        });
    }

    /// Per-row drop target — determines exact insertion position within a group.
    fn setup_row_drop_target(&self, tab_row: &TabRow) {
        let rows = self.rows.clone();
        let group_widgets = self.group_widgets.clone();
        let default_list = self.default_list.clone();
        let on_moved = self.on_tab_moved.clone();

        tab_row.setup_drop_target(self.dragging_id.clone(), move |dragged_id, target_id| {
            let mut rows_ref = rows.borrow_mut();

            let Some((_, target_group_str)) = rows_ref.get(&target_id) else { return };
            let target_group = target_group_str.clone();

            // Find the target ListBox and the target row's index
            let target_list = if target_group == DEFAULT_GROUP {
                default_list.clone()
            } else {
                let Some(list) = group_widgets.borrow().get(&target_group).map(|gw| gw.list_box.clone())
                    else { return };
                list
            };

            let Some((target_row, _)) = rows_ref.get(&target_id) else { return };
            let Some(target_index) = row_index_in_list(target_row.widget(), &target_list) else { return };

            let Some((dragged_row, current_group)) = rows_ref.get_mut(&dragged_id) else { return };
            let current_group_str = current_group.clone();

            let same_list = current_group_str == target_group;

            // Find dragged row's current index (needed for same-list adjustment)
            let dragged_index = if same_list {
                row_index_in_list(dragged_row.widget(), &target_list)
            } else {
                None
            };

            // Remove from old ListBox
            if let Some(parent) = dragged_row.widget().parent() {
                let old_list = if current_group_str == DEFAULT_GROUP {
                    Some(default_list.clone())
                } else {
                    group_widgets.borrow().get(current_group_str.as_str()).map(|gw| gw.list_box.clone())
                };

                if let Some(list) = old_list {
                    list.remove(&parent);
                }
            }

            // Always insert after the target row
            let mut insert_index = target_index + 1;

            // Adjust for same-list removal shifting indices down
            if same_list
                && let Some(di) = dragged_index
                    && di < insert_index {
                        insert_index -= 1;
                    }

            // Insert at computed position
            target_list.insert(dragged_row.widget(), insert_index);

            *current_group = target_group.clone();
            drop(rows_ref);

            // Expand target group if collapsed — must run after dropping the rows
            // borrow because on_toggle re-borrows rows.
            if target_group != DEFAULT_GROUP
                && let Some(gw) = group_widgets.borrow().get(target_group.as_str()) {
                    gw.expand();
                }

            if let Some(ref callback) = *on_moved.borrow() {
                callback(dragged_id, target_group, insert_index);
            }
        });
    }

    pub fn add_tab(&self, session: &Session, after: Option<&str>) {
        let tab_row = TabRow::new(&session.id, &session.title);
        tab_row.set_color_index(session.color_index);
        tab_row.setup_drag_source(self.dragging_id.clone());
        self.setup_row_drop_target(&tab_row);

        let list = self.list_for_group(&session.group_id)
            .unwrap_or_else(|| self.default_list.clone());

        // Insert after the specified session if it's in the same group, otherwise append
        let inserted = after
            .and_then(|id| self.rows.borrow().get(id).map(|(r, g)| (r.widget().clone(), g.clone())))
            .filter(|(_, group)| *group == session.group_id)
            .and_then(|(widget, _)| row_index_in_list(&widget, &list))
            .map(|index| list.insert(tab_row.widget(), index + 1));

        if inserted.is_none() {
            list.append(tab_row.widget());
        }

        self.rows.borrow_mut().insert(
            session.id.clone(),
            (tab_row, session.group_id.clone()),
        );

        self.collapsed_bar.add_dot(
            &session.id,
            crate::session::SessionStatus::Idle,
            false,
        );
    }

    pub fn move_tab_to_group(&self, session_id: &str, new_group_id: &str) {
        let mut rows = self.rows.borrow_mut();
        let Some((row, current_group)) = rows.get_mut(session_id) else { return };

        if *current_group == new_group_id { return; }

        let Some(new_list) = self.list_for_group(new_group_id) else { return };

        if let Some(parent) = row.widget().parent()
            && let Some(old_list) = self.list_for_group(current_group) {
                old_list.remove(&parent);
            }

        new_list.append(row.widget());
        *current_group = new_group_id.to_string();
    }

    pub fn remove_tab(&self, session_id: &str) {
        let removed = self.rows.borrow_mut().remove(session_id);

        if let Some((row, group_id)) = removed {
            let was_peeking = row.is_peeking();

            if let Some(parent) = row.widget().parent()
                && let Some(list) = self.list_for_group(&group_id) {
                    list.remove(&parent);
                }

            if was_peeking {
                self.reconcile_group_peek(&group_id);
            }
        }

        self.collapsed_bar.remove_dot(session_id);
    }

    pub fn set_active(&self, session_id: &str) {
        let rows = self.rows.borrow();

        // Find previously active row: if it was peeking, clear its peek
        let mut groups_to_reconcile = Vec::new();

        for (id, (row, group_id)) in rows.iter() {
            let was_active = row.is_active();
            row.set_active(id == session_id);

            if was_active && id != session_id && row.is_peeking()
                && !row.should_peek()
            {
                row.set_peeking(false);
                groups_to_reconcile.push(group_id.clone());
            }
        }

        // If the new active tab is in a collapsed group, peek it
        if let Some((row, group_id)) = rows.get(session_id)
            && *group_id != DEFAULT_GROUP
                && self.group_widgets.borrow().get(group_id.as_str()).is_some_and(|gw| gw.is_collapsed())
            {
                row.set_peeking(true);
                groups_to_reconcile.push(group_id.clone());
            }

        drop(rows);

        for gid in &groups_to_reconcile {
            self.reconcile_group_peek_only(gid);
        }

        if !groups_to_reconcile.is_empty() {
            self.refresh_collapsed_bar();
        }

        self.collapsed_bar.update_active(session_id, true);

        // Defer scroll-into-view until GTK has processed layout changes (peek toggles)
        let collapsed = self.collapsed.clone();
        let rows = self.rows.clone();
        let scroll = self.scroll.clone();
        let content = self.content.clone();
        let session_id = session_id.to_string();

        glib::idle_add_local_once(move || {
            if collapsed.get() {
                return;
            }

            let rows = rows.borrow();
            let Some((row, _)) = rows.get(&session_id) else { return };
            let Some(parent) = row.widget().parent() else { return };
            let Some(bounds) = parent.compute_bounds(&content) else { return };

            let adj = scroll.vadjustment();
            let row_top = bounds.y() as f64;
            let row_bottom = (bounds.y() + bounds.height()) as f64;
            let view_top = adj.value();
            let view_bottom = view_top + adj.page_size();

            if row_top < view_top {
                adj.set_value(row_top);
            } else if row_bottom > view_bottom {
                adj.set_value(row_bottom - adj.page_size());
            }
        });
    }

    pub fn update_title(&self, session_id: &str, title: &str) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_title(title);
        }
    }

    pub fn tab_title(&self, session_id: &str) -> Option<String> {
        self.rows.borrow().get(session_id).map(|(row, _)| row.current_title())
    }

    /// Highlight tabs that are currently displayed in a multi-session split view.
    pub fn set_split_visible(&self, visible_session_ids: &[String]) {
        let rows = self.rows.borrow();
        for (id, (row, _)) in rows.iter() {
            let is_visible = visible_session_ids.iter().any(|vid| vid == id);
            row.set_split_visible(is_visible);
        }
    }

    pub fn update_subtitle(&self, session_id: &str, text: &str) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_subtitle(text);
        }
    }

    pub fn update_cwd(&self, session_id: &str, folder_name: &str, display_path: &str) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.update_cwd(folder_name, display_path);
        }
    }

    pub fn update_browser_display(&self, session_id: &str, title: &str, url: &str) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_browser_display(title, url);
        }
    }

    pub fn update_badge(&self, session_id: &str, count: u32) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_badge_count(count);
        }
    }

    pub fn update_status(&self, session_id: &str, status: &crate::session::SessionStatus) {
        let is_running = if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_status(status);
            row.is_running()
        } else {
            false
        };

        self.collapsed_bar.update_status(session_id, status);

        if is_running {
            self.peek_tab(session_id);
        } else {
            self.unpeek_tab(session_id);
        }
    }

    pub fn update_branch(&self, session_id: &str, branch: Option<&str>) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_branch(branch);
        }
    }

    pub fn update_pr(&self, session_id: &str, pr: Option<(&str, &str)>) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_pr(pr);
        }
    }

    pub fn update_notification_preview(&self, session_id: &str, text: Option<&str>) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.set_notification_preview(text);
        }
    }

    pub fn setup_context_menu(&self, session_id: &str) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            row.setup_context_menu(session_id);
        }
    }

    pub fn show_tab_indices(&self) {
        let visible = self.ordered_visible_session_ids();
        let rows = self.rows.borrow();

        // Hide all first to clear stale indices on collapsed-group tabs
        for (row, _) in rows.values() {
            row.set_index_visible(None);
        }

        for (i, id) in visible.iter().enumerate() {
            if let Some((row, _)) = rows.get(id) {
                row.set_index_visible(if i < 9 { Some((i + 1) as u32) } else { None });
            }
        }
    }

    pub fn hide_tab_indices(&self) {
        for (row, _) in self.rows.borrow().values() {
            row.set_index_visible(None);
        }
    }

    pub fn wire_tab_click<F: Fn(String, bool) + Clone + 'static>(&self, session_id: &str, f: F) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            let id = session_id.to_string();
            let gesture = gtk4::GestureClick::new();
            gesture.set_button(1);
            let f = f.clone();
            gesture.connect_released(move |gesture, n_press, _, _| {
                if n_press == 1 {
                    let ctrl = gesture
                        .current_event_state()
                        .contains(gdk::ModifierType::CONTROL_MASK);
                    gesture.set_state(gtk4::EventSequenceState::Claimed);
                    f(id.clone(), ctrl);
                }
            });
            row.widget().add_controller(gesture);
        }
    }

    pub fn connect_new_tab<F: Fn() + Clone + 'static>(&self, f: F) {
        self.default_add_btn.connect_clicked({
            let f = f.clone();
            move |_| f()
        });
    }

    pub fn connect_new_group<F: Fn() + 'static>(&self, f: F) {
        self.new_group_btn.connect_clicked(move |_| f());
    }

    pub fn add_group(&self, id: &str, name: &str, placement: GroupPlacement) {
        let group_widget = TabGroupWidget::new(id, name);
        group_widget.setup_context_menu(id);
        group_widget.setup_drag_source(self.dragging_group_id.clone());

        // Handle peek state when toggling group collapse
        let rows_for_toggle = self.rows.clone();
        let gid_for_toggle = id.to_string();
        let group_widgets_for_toggle = self.group_widgets.clone();
        let on_visibility = self.on_group_visibility_changed.clone();
        let on_expanded = self.on_group_expanded.clone();
        let gid_for_expand = id.to_string();
        group_widget.set_on_toggle(move |collapsed| {
            let rows = rows_for_toggle.borrow();

            if collapsed {
                // Collapsing: peek the active tab and tabs with unread notifications
                for (row, gid) in rows.values() {
                    if *gid == gid_for_toggle && row.should_peek() {
                        row.set_peeking(true);
                    }
                }

                let group_widgets = group_widgets_for_toggle.borrow();
                reconcile_peek_for_group(&gid_for_toggle, &rows, &group_widgets);
            } else {
                // Expanding: clear peek flags
                for (row, gid) in rows.values() {
                    if *gid == gid_for_toggle && row.is_peeking() {
                        row.set_peeking(false);
                    }
                }
            }

            drop(rows);

            if let Some(ref callback) = *on_visibility.borrow() {
                callback();
            }

            if !collapsed
                && let Some(ref callback) = *on_expanded.borrow() {
                    callback(&gid_for_expand);
            }
        });

        // Per-row drop targets handle positioning; header handles collapsed/empty groups
        self.setup_list_fallback_drop_target(&group_widget.list_box, id);
        self.setup_header_drop_target(group_widget.header_widget(), id);

        // Append at the end first (keeping new_group_btn last), then reposition
        // per `placement`. Mirrors the reorder idiom in setup_group_drop_target.
        self.content.remove(&self.new_group_btn);
        self.content.append(group_widget.widget());
        self.content.append(&self.new_group_btn);

        // Resolve the Vec insertion index and the widget to reorder after, using
        // short-lived borrows that are dropped before we mutate the maps below
        // (RefCell would panic at runtime on an overlapping borrow_mut).
        let (pos, reorder_after) = {
            let groups = self.groups.borrow();

            match placement {
                GroupPlacement::End => (groups.len(), None),
                GroupPlacement::First => (
                    0,
                    Some(self.groups_header.clone().upcast::<gtk4::Widget>()),
                ),
                GroupPlacement::After(ref gid) => match groups.iter().position(|g| g.id == *gid) {
                    Some(i) => (
                        i + 1,
                        self.group_widgets.borrow().get(gid).map(|gw| gw.widget().clone()),
                    ),
                    // Defensive only — the team path builds `After` from a live
                    // group id, so the target always exists. Fall back to append.
                    None => (groups.len(), None),
                },
            }
        };

        if let Some(reference) = reorder_after {
            self.content.reorder_child_after(group_widget.widget(), Some(&reference));
        }

        self.groups.borrow_mut().insert(pos, GroupEntry {
            id: id.to_string(),
            name: name.to_string(),
        });
        self.group_widgets.borrow_mut().insert(id.to_string(), Rc::new(group_widget));

        // Group drop target must be set up after inserting into group_widgets
        self.setup_group_drop_target(id);
    }

    pub fn remove_group(&self, group_id: &str) {
        // Move tabs from this group back to default
        let mut rows = self.rows.borrow_mut();
        let session_ids: Vec<String> = rows.iter()
            .filter(|(_, (_, gid))| gid == group_id)
            .map(|(sid, _)| sid.clone())
            .collect();

        for sid in &session_ids {
            if let Some((row, gid)) = rows.get_mut(sid) {
                if let Some(parent) = row.widget().parent()
                    && let Some(list) = self.list_for_group(gid) {
                        list.remove(&parent);
                    }
                self.default_list.append(row.widget());
                *gid = crate::session::DEFAULT_GROUP.to_string();
            }
        }
        drop(rows);

        // Remove the group widget
        if let Some(gw) = self.group_widgets.borrow_mut().remove(group_id) {
            self.content.remove(gw.widget());
        }
        self.groups.borrow_mut().retain(|g| g.id != group_id);
    }

    /// Count tabs belonging to a specific group.
    pub fn tab_count_in_group(&self, group_id: &str) -> usize {
        self.rows.borrow().values()
            .filter(|(_, gid)| gid == group_id)
            .count()
    }

    pub fn expand_group(&self, group_id: &str) {
        let gw = self.group_widgets.borrow().get(group_id).cloned();

        if let Some(gw) = gw {
            gw.expand();
        }
    }

    pub fn collapse_group(&self, group_id: &str) {
        let gw = self.group_widgets.borrow().get(group_id).cloned();

        if let Some(gw) = gw {
            gw.collapse();
        }
    }

    pub fn is_group_collapsed(&self, group_id: &str) -> bool {
        self.group_widgets.borrow().get(group_id).is_some_and(|gw| gw.is_collapsed())
    }

    /// Make a single tab "peek" out of its collapsed group.
    pub fn peek_tab(&self, session_id: &str) {
        let rows = self.rows.borrow();
        let Some((row, group_id)) = rows.get(session_id) else { return };

        if *group_id == DEFAULT_GROUP {
            return;
        }

        let group_id = group_id.clone();

        if !self.group_widgets.borrow().get(&group_id).is_some_and(|gw| gw.is_collapsed()) {
            return;
        }

        row.set_peeking(true);
        drop(rows);
        self.reconcile_group_peek(&group_id);
    }

    /// Remove peek state from a tab (skips the active tab, whose peek is managed by `set_active`).
    pub fn unpeek_tab(&self, session_id: &str) {
        let rows = self.rows.borrow();
        let Some((row, group_id)) = rows.get(session_id) else { return };

        if !row.is_peeking() || row.should_peek() {
            return;
        }

        let group_id = group_id.clone();
        row.set_peeking(false);
        drop(rows);
        self.reconcile_group_peek(&group_id);
    }

    /// Reconcile a collapsed group's list_box visibility based on peek state of its rows.
    /// Also refreshes the collapsed bar if the sidebar is collapsed.
    fn reconcile_group_peek(&self, group_id: &str) {
        self.reconcile_group_peek_only(group_id);
        self.refresh_collapsed_bar();
    }

    /// Reconcile without refreshing the collapsed bar.
    /// Use when batching multiple reconciliations — call `refresh_collapsed_bar` once after.
    fn reconcile_group_peek_only(&self, group_id: &str) {
        if group_id == DEFAULT_GROUP {
            return;
        }

        let rows = self.rows.borrow();
        let group_widgets = self.group_widgets.borrow();
        reconcile_peek_for_group(group_id, &rows, &group_widgets);
    }

    pub fn connect_group_new_tab<F: Fn(String) + Clone + 'static>(&self, group_id: &str, f: F) {
        if let Some(gw) = self.group_widgets.borrow().get(group_id) {
            let gid = group_id.to_string();
            gw.add_btn.connect_clicked(move |_| f(gid.clone()));
        }
    }

    pub fn wire_close_button<F: Fn(String) + Clone + 'static>(&self, session_id: &str, f: F) {
        if let Some((row, _)) = self.rows.borrow().get(session_id) {
            let id = session_id.to_string();
            row.connect_close(move || f(id.clone()));
        }
    }

    pub fn group_ids(&self) -> Vec<(String, String, bool)> {
        let widgets = self.group_widgets.borrow();

        self.groups.borrow().iter().map(|g| {
            let collapsed = widgets.get(&g.id).is_some_and(|gw| gw.is_collapsed());
            (g.id.clone(), g.name.clone(), collapsed)
        }).collect()
    }

    /// Return visible session IDs (skipping collapsed groups, but including peeked tabs) in sidebar order.
    pub fn ordered_visible_session_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();

        collect_ids_from_list(&self.default_list, &mut ids);

        let rows = self.rows.borrow();

        for entry in self.groups.borrow().iter() {
            if let Some(gw) = self.group_widgets.borrow().get(&entry.id) {
                if !gw.is_collapsed() {
                    collect_ids_from_list(&gw.list_box, &mut ids);
                } else {
                    // Include peeking tabs from collapsed groups
                    collect_peeking_ids_from_list(&gw.list_box, &rows, &mut ids);
                }
            }
        }

        ids
    }

    /// Return all session IDs in visual sidebar order:
    /// default group rows first, then each named group's rows in display order.
    pub fn ordered_session_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();

        collect_ids_from_list(&self.default_list, &mut ids);

        for entry in self.groups.borrow().iter() {
            if let Some(gw) = self.group_widgets.borrow().get(&entry.id) {
                collect_ids_from_list(&gw.list_box, &mut ids);
            }
        }

        ids
    }

    /// Return group IDs in visual sidebar order: default group first, then named groups.
    pub fn ordered_group_ids(&self) -> Vec<String> {
        let mut group_ids = vec![crate::session::DEFAULT_GROUP.to_string()];

        for entry in self.groups.borrow().iter() {
            group_ids.push(entry.id.clone());
        }

        group_ids
    }

    /// Return visible group IDs (skipping collapsed groups) in sidebar order.
    pub fn ordered_visible_group_ids(&self) -> Vec<String> {
        let mut group_ids = vec![crate::session::DEFAULT_GROUP.to_string()];

        for entry in self.groups.borrow().iter() {
            if let Some(gw) = self.group_widgets.borrow().get(&entry.id)
                && !gw.is_collapsed() {
                    group_ids.push(entry.id.clone());
                }
        }

        group_ids
    }

    /// Return the first session ID in a group (visual order), or None if empty.
    pub fn first_session_id_in_group(&self, group_id: &str) -> Option<String> {
        let list = self.list_for_group(group_id)?;

        list.row_at_index(0)
            .and_then(|row| row.child())
            .map(|child| child.widget_name().to_string())
    }

    /// Return session IDs in visual order within a specific group.
    pub fn ordered_session_ids_in_group(&self, group_id: &str) -> Vec<String> {
        let Some(list) = self.list_for_group(group_id) else { return Vec::new() };
        let mut ids = Vec::new();
        collect_ids_from_list(&list, &mut ids);
        ids
    }

    /// Return the group ID that a session belongs to.
    pub fn group_id_for_session(&self, session_id: &str) -> Option<String> {
        self.rows.borrow().get(session_id).map(|(_, gid)| gid.clone())
    }

    /// Find a named group by its display name. Returns the group ID if found.
    pub fn find_group_by_name(&self, name: &str) -> Option<String> {
        self.groups.borrow().iter()
            .find(|g| g.name == name)
            .map(|g| g.id.clone())
    }

    pub fn find_group_name(&self, group_id: &str) -> Option<String> {
        self.groups.borrow().iter()
            .find(|g| g.id == group_id)
            .map(|g| g.name.clone())
    }

    pub fn rename_group(&self, group_id: &str, new_name: &str) {
        if let Some(entry) = self.groups.borrow_mut().iter_mut().find(|g| g.id == group_id) {
            entry.name = new_name.to_string();
        }

        if let Some(widget) = self.group_widgets.borrow().get(group_id) {
            widget.set_name(new_name);
        }
    }
}

/// Reconcile a collapsed group's list_box visibility based on peek state of its rows.
/// Shared between `Sidebar::reconcile_group_peek` and the group toggle callback.
fn reconcile_peek_for_group(
    group_id: &str,
    rows: &HashMap<String, (TabRow, String)>,
    group_widgets: &HashMap<String, Rc<TabGroupWidget>>,
) {
    let Some(gw) = group_widgets.get(group_id) else { return };

    if !gw.is_collapsed() {
        return;
    }

    // Single pass: set per-row visibility and track whether any row is peeking
    let mut has_peeking = false;
    let mut idx = 0;

    while let Some(list_row) = gw.list_box.row_at_index(idx) {
        if let Some(child) = list_row.child() {
            let sid = child.widget_name().to_string();
            let is_peeking = rows.get(&sid).is_some_and(|(r, _)| r.is_peeking());

            if is_peeking {
                has_peeking = true;
            }

            list_row.set_visible(is_peeking);
        }

        idx += 1;
    }

    if has_peeking {
        gw.list_box.set_visible(true);
    } else {
        gw.restore_all_row_visibility();
        gw.list_box.set_visible(false);
    }
}

fn collect_ids_from_list(list: &ListBox, ids: &mut Vec<String>) {
    let mut idx = 0;

    while let Some(row) = list.row_at_index(idx) {
        if let Some(child) = row.child() {
            ids.push(child.widget_name().to_string());
        }

        idx += 1;
    }
}

/// Collect session IDs of peeking tabs from a ListBox.
fn collect_peeking_ids_from_list(
    list: &ListBox,
    rows: &HashMap<String, (TabRow, String)>,
    ids: &mut Vec<String>,
) {
    let mut idx = 0;

    while let Some(row) = list.row_at_index(idx) {
        if let Some(child) = row.child() {
            let sid = child.widget_name().to_string();

            if rows.get(&sid).is_some_and(|(r, _)| r.is_peeking()) {
                ids.push(sid);
            }
        }

        idx += 1;
    }
}

/// Find the index of a tab row widget within its parent ListBox.
fn row_index_in_list(tab_widget: &gtk4::Widget, list: &ListBox) -> Option<i32> {
    let list_box_row = tab_widget.parent()?;
    let mut index = 0;
    let mut child = list.first_child();

    while let Some(c) = child {
        if c == list_box_row {
            return Some(index);
        }

        index += 1;
        child = c.next_sibling();
    }

    None
}
