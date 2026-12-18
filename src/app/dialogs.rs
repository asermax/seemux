use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{EventControllerKey, Orientation, Overlay, gdk::Key, gio, glib};

use crate::session::manager::{self, SessionManager};

fn home_dir() -> Option<String> {
    std::env::var("HOME").ok().filter(|h| !h.is_empty())
}

/// Normalize a user-provided working directory path:
/// trims whitespace, expands leading `~` or `~/` using `home`, and strips
/// redundant trailing `/` (preserving `"/"`). Returns `None` if empty.
pub(crate) fn normalize_working_dir(raw: &str, home: Option<&str>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let expanded = if trimmed == "~" {
        home.filter(|h| !h.is_empty())
            .map(|h| h.to_string())
            .unwrap_or_else(|| trimmed.to_string())
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        match home.filter(|h| !h.is_empty()) {
            Some(h) => format!("{}/{}", h.trim_end_matches('/'), rest),
            None => trimmed.to_string(),
        }
    } else {
        trimmed.to_string()
    };

    let stripped = expanded.trim_end_matches('/');
    if stripped.is_empty() {
        Some("/".to_string())
    } else {
        Some(stripped.to_string())
    }
}

/// Validate a directory field input. Empty input is valid (`Ok(None)`).
fn validate_dir_input(raw: &str, home: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(normalized) = normalize_working_dir(raw, home) else {
        return Ok(None);
    };

    if std::path::Path::new(&normalized).is_dir() {
        Ok(Some(normalized))
    } else {
        Err("Directory does not exist")
    }
}

/// Verify that an optional group working directory still exists on disk.
/// Logs a warning and falls back to `None` if the directory was deleted.
pub(crate) fn resolve_existing_dir(dir: Option<&str>) -> Option<String> {
    let path = dir?;
    if std::path::Path::new(path).is_dir() {
        Some(path.to_string())
    } else {
        eprintln!("seemux: group working directory does not exist, falling back to default: {path}");
        None
    }
}

fn attach_escape_dismiss(
    card: &gtk4::Box,
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
) {
    let key_controller = EventControllerKey::new();
    key_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let overlay_esc = overlay.clone();
    let card_esc = card.clone();
    let mgr_esc = manager.clone();
    key_controller.connect_key_pressed(move |_, key, _, _| {
        if key == Key::Escape {
            overlay_esc.remove_overlay(&card_esc);
            super::refocus_terminal(&mgr_esc);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    card.add_controller(key_controller);
}

fn build_dir_picker_row(
    overlay: &Overlay,
    prefill: Option<&str>,
    placeholder: &str,
    error_label: &gtk4::Label,
) -> (gtk4::Box, gtk4::Entry) {
    use gtk4::{Box as GtkBox, Button, Entry};

    let row = GtkBox::new(Orientation::Horizontal, 6);

    let entry = Entry::new();
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some(placeholder));
    if let Some(dir) = prefill {
        entry.set_text(&manager::display_path(dir));
    }

    let err_on_change = error_label.clone();
    entry.connect_changed(move |_| {
        err_on_change.set_visible(false);
    });

    let browse_btn = Button::with_label("Browse\u{2026}");
    let overlay_browse = overlay.clone();
    let entry_browse = entry.clone();
    let err_browse = error_label.clone();
    browse_btn.connect_clicked(move |_| {
        let dialog = gtk4::FileDialog::builder()
            .title("Select group directory")
            .build();

        let current_text = entry_browse.text();
        if let Some(existing) = normalize_working_dir(&current_text, home_dir().as_deref())
            && std::path::Path::new(&existing).is_dir()
        {
            dialog.set_initial_folder(Some(&gio::File::for_path(&existing)));
        }

        let parent_window = overlay_browse.root().and_downcast::<gtk4::Window>();
        let entry_result = entry_browse.clone();
        let err_result = err_browse.clone();
        dialog.select_folder(parent_window.as_ref(), gio::Cancellable::NONE, move |res| {
            if let Ok(file) = res
                && let Some(path) = file.path()
            {
                let path_str = path.to_string_lossy();
                entry_result.set_text(&manager::display_path(&path_str));
                err_result.set_visible(false);
            }
        });
    });

    row.append(&entry);
    row.append(&browse_btn);

    (row, entry)
}

fn create_overlay_card() -> gtk4::Box {
    use gtk4::Orientation;
    let card = gtk4::Box::new(Orientation::Vertical, 12);
    card.add_css_class("overlay-card");
    card.set_halign(gtk4::Align::Center);
    card.set_valign(gtk4::Align::Center);
    card.set_margin_top(16);
    card.set_margin_bottom(16);
    card.set_margin_start(16);
    card.set_margin_end(16);
    card.set_width_request(300);
    card
}

/// Generic centered entry-form overlay. Both "New Group" and "Rename Group" are thin wrappers.
fn show_entry_overlay<F: Fn(String) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    label_text: &str,
    prefill: Option<&str>,
    placeholder: Option<&str>,
    button_label: &str,
    on_submit: F,
) {
    use gtk4::{Box as GtkBox, Button, Entry, Label};

    let card = create_overlay_card();

    let label = Label::new(Some(label_text));
    label.set_xalign(0.0);

    let entry = Entry::new();

    if let Some(text) = prefill {
        entry.set_text(text);
    }

    if let Some(text) = placeholder {
        entry.set_placeholder_text(Some(text));
    }

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let submit_btn = Button::with_label(button_label);
    submit_btn.add_css_class("suggested-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&submit_btn);

    card.append(&label);
    card.append(&entry);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    cancel_btn.connect_clicked(move |_| {
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let submit = {
        let overlay = overlay.clone();
        let card = card.clone();
        let entry = entry.clone();
        let on_submit = Rc::new(on_submit);
        let mgr = manager.clone();

        move || {
            let name = entry.text().to_string();

            if !name.is_empty() {
                on_submit(name);
            }

            overlay.remove_overlay(&card);
            super::refocus_terminal(&mgr);
        }
    };

    let submit_click = submit.clone();
    submit_btn.connect_clicked(move |_| submit_click());

    entry.connect_activate(move |_| submit());

    // Handle Escape to dismiss
    let key_controller = EventControllerKey::new();
    let overlay_esc = overlay.clone();
    let card_esc = card.clone();
    let mgr_esc = manager.clone();
    key_controller.connect_key_pressed(move |_, key, _, _| {
        if key == Key::Escape {
            overlay_esc.remove_overlay(&card_esc);
            super::refocus_terminal(&mgr_esc);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    entry.add_controller(key_controller);

    entry.grab_focus();

    if prefill.is_some() {
        entry.select_region(0, -1);
    }
}

pub(crate) fn show_new_group_overlay<F: Fn(String, Option<String>, bool) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    on_create: F,
) {
    use gtk4::{Box as GtkBox, Button, CheckButton, Entry, Label};

    let card = create_overlay_card();
    card.set_width_request(360);

    let name_label = Label::new(Some("Group name:"));
    name_label.set_xalign(0.0);

    let name_entry = Entry::new();
    name_entry.set_placeholder_text(Some("Enter group name"));

    let dir_label = Label::new(Some("Directory (optional):"));
    dir_label.set_xalign(0.0);

    let error_label = Label::new(None);
    error_label.add_css_class("overlay-error");
    error_label.set_xalign(0.0);
    error_label.set_visible(false);

    let (dir_row, dir_entry) = build_dir_picker_row(
        overlay,
        None,
        "e.g. ~/projects/app",
        &error_label,
    );

    let worktree_check = CheckButton::with_label("Create a Git worktree for each new tab");
    worktree_check.set_sensitive(false);

    let wt_check_on_dir = worktree_check.clone();
    dir_entry.connect_changed(move |entry| {
        let has_dir = !entry.text().trim().is_empty();
        wt_check_on_dir.set_sensitive(has_dir);
        if !has_dir {
            wt_check_on_dir.set_active(false);
        }
    });

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let create_btn = Button::with_label("Create");
    create_btn.add_css_class("suggested-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&create_btn);

    card.append(&name_label);
    card.append(&name_entry);
    card.append(&dir_label);
    card.append(&dir_row);
    card.append(&worktree_check);
    card.append(&error_label);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    cancel_btn.connect_clicked(move |_| {
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let submit = {
        let overlay = overlay.clone();
        let card = card.clone();
        let name_entry = name_entry.clone();
        let dir_entry = dir_entry.clone();
        let worktree_check = worktree_check.clone();
        let error_label = error_label.clone();
        let on_create = Rc::new(on_create);
        let mgr = manager.clone();

        move || {
            let name = name_entry.text().to_string();
            if name.trim().is_empty() {
                name_entry.grab_focus();
                return;
            }

            let dir_raw = dir_entry.text().to_string();
            let working_dir = match validate_dir_input(&dir_raw, home_dir().as_deref()) {
                Ok(dir) => dir,
                Err(msg) => {
                    error_label.set_text(msg);
                    error_label.set_visible(true);
                    dir_entry.grab_focus();
                    return;
                }
            };

            let worktree_mode = working_dir.is_some() && worktree_check.is_active();
            overlay.remove_overlay(&card);
            on_create(name, working_dir, worktree_mode);
            if !worktree_mode {
                super::refocus_terminal(&mgr);
            }
        }
    };

    let submit_click = submit.clone();
    create_btn.connect_clicked(move |_| submit_click());

    let submit_name = submit.clone();
    name_entry.connect_activate(move |_| submit_name());

    dir_entry.connect_activate(move |_| submit());

    attach_escape_dismiss(&card, overlay, manager);
    name_entry.grab_focus();
}

pub(crate) fn show_set_group_dir_overlay<F: Fn(Option<String>) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    current_dir: Option<&str>,
    on_save: F,
) {
    use gtk4::{Box as GtkBox, Button, Label};

    let card = create_overlay_card();
    card.set_width_request(360);

    let dir_label = Label::new(Some("Set group directory:"));
    dir_label.set_xalign(0.0);

    let error_label = Label::new(None);
    error_label.add_css_class("overlay-error");
    error_label.set_xalign(0.0);
    error_label.set_visible(false);

    let (dir_row, dir_entry) = build_dir_picker_row(
        overlay,
        current_dir,
        "Leave empty to clear (e.g. ~/projects/app)",
        &error_label,
    );

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let save_btn = Button::with_label("Save");
    save_btn.add_css_class("suggested-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&save_btn);

    card.append(&dir_label);
    card.append(&dir_row);
    card.append(&error_label);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    cancel_btn.connect_clicked(move |_| {
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let submit = {
        let overlay = overlay.clone();
        let card = card.clone();
        let dir_entry = dir_entry.clone();
        let error_label = error_label.clone();
        let on_save = Rc::new(on_save);
        let mgr = manager.clone();

        move || {
            let dir_raw = dir_entry.text().to_string();
            let working_dir = match validate_dir_input(&dir_raw, home_dir().as_deref()) {
                Ok(dir) => dir,
                Err(msg) => {
                    error_label.set_text(msg);
                    error_label.set_visible(true);
                    dir_entry.grab_focus();
                    return;
                }
            };

            on_save(working_dir);
            overlay.remove_overlay(&card);
            super::refocus_terminal(&mgr);
        }
    };

    let submit_click = submit.clone();
    save_btn.connect_clicked(move |_| submit_click());

    dir_entry.connect_activate(move |_| submit());

    attach_escape_dismiss(&card, overlay, manager);
    dir_entry.grab_focus();

    if current_dir.is_some() {
        dir_entry.select_region(0, -1);
    }
}

pub(crate) fn show_rename_group_overlay<F: Fn(String) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    current_name: &str,
    on_rename: F,
) {
    show_entry_overlay(
        overlay,
        manager,
        "Rename group:",
        Some(current_name),
        None,
        "Rename",
        on_rename,
    );
}

/// Show a centered confirmation dialog as an overlay child.
pub(crate) fn show_confirm_overlay<F: Fn() + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    title: &str,
    detail: &str,
    on_confirm: F,
) {
    use gtk4::{Box as GtkBox, Button, Label};

    let card = create_overlay_card();

    let title_label = Label::new(Some(title));
    title_label.add_css_class("title-3");

    let detail_label = Label::new(Some(detail));
    detail_label.set_wrap(true);
    detail_label.set_xalign(0.0);

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let confirm_btn = Button::with_label("Delete");
    confirm_btn.add_css_class("destructive-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&confirm_btn);

    card.append(&title_label);
    card.append(&detail_label);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    cancel_btn.connect_clicked(move |_| {
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let overlay_confirm = overlay.clone();
    let card_confirm = card.clone();
    let mgr_confirm = manager.clone();
    confirm_btn.connect_clicked(move |_| {
        on_confirm();
        overlay_confirm.remove_overlay(&card_confirm);
        super::refocus_terminal(&mgr_confirm);
    });
}

/// URL input overlay for creating browser tabs. Follows DES-007 (Overlay Dialog Pattern).
pub(crate) fn show_url_input_overlay<F: Fn(String) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    on_submit: F,
) {
    use gtk4::{Box as GtkBox, Button, Entry, Label};

    let card = create_overlay_card();

    let title = Label::new(Some("Open browser tab"));
    title.add_css_class("title-3");
    title.set_xalign(0.0);

    let entry = Entry::new();
    entry.set_placeholder_text(Some("Enter URL..."));

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let open_btn = Button::with_label("Open");
    open_btn.add_css_class("suggested-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&open_btn);

    card.append(&title);
    card.append(&entry);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    cancel_btn.connect_clicked(move |_| {
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let submit = {
        let overlay = overlay.clone();
        let card = card.clone();
        let entry = entry.clone();
        let on_submit = Rc::new(on_submit);
        let mgr = manager.clone();

        move || {
            let text = entry.text().to_string();

            if let Some(url) = manager::normalize_url(&text) {
                on_submit(url);
            }

            overlay.remove_overlay(&card);
            super::refocus_terminal(&mgr);
        }
    };

    let submit_click = submit.clone();
    open_btn.connect_clicked(move |_| submit_click());

    entry.connect_activate(move |_| submit());

    let key_controller = EventControllerKey::new();
    let overlay_esc = overlay.clone();
    let card_esc = card.clone();
    let mgr_esc = manager.clone();
    key_controller.connect_key_pressed(move |_, key, _, _| {
        if key == Key::Escape {
            overlay_esc.remove_overlay(&card_esc);
            super::refocus_terminal(&mgr_esc);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    entry.add_controller(key_controller);

    entry.grab_focus();
}

/// Error overlay shown when Carbonyl is not available. Follows DES-007.
pub(crate) fn show_browser_error_overlay(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    message: &str,
) {
    use gtk4::{Box as GtkBox, Button, Label};

    let card = create_overlay_card();

    let title_label = Label::new(Some("Carbonyl Not Found"));
    title_label.add_css_class("title-3");

    let detail_label = Label::new(Some(message));
    detail_label.set_wrap(true);
    detail_label.set_xalign(0.0);

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let ok_btn = Button::with_label("OK");

    btn_box.append(&ok_btn);

    card.append(&title_label);
    card.append(&detail_label);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_ok = overlay.clone();
    let card_ok = card.clone();
    let mgr_ok = manager.clone();
    ok_btn.connect_clicked(move |_| {
        overlay_ok.remove_overlay(&card_ok);
        super::refocus_terminal(&mgr_ok);
    });
}

/// Quick modal for creating a new Git worktree tab inside a group.
/// Pressing Enter with an empty branch auto-generates a unique branch name.
pub(crate) fn show_new_worktree_overlay<F: Fn(crate::worktree::CreatedWorktree) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    group_name: &str,
    group_dir: &str,
    on_created: F,
) {
    use std::cell::Cell;
    use std::path::PathBuf;
    use gtk4::{Box as GtkBox, Button, Entry, Label};

    let card = create_overlay_card();
    card.set_width_request(380);

    let title = Label::new(Some(&format!("New worktree tab — {group_name}")));
    title.add_css_class("title-3");
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let dir_subtitle = Label::new(Some(&manager::display_path(group_dir)));
    dir_subtitle.add_css_class("overlay-muted");
    dir_subtitle.set_xalign(0.0);
    dir_subtitle.set_ellipsize(gtk4::pango::EllipsizeMode::Start);

    let branch_label = Label::new(Some("Branch (optional):"));
    branch_label.set_xalign(0.0);

    let branch_entry = Entry::new();
    branch_entry.set_placeholder_text(Some("Leave empty for auto (wt/...)"));

    let base_label = Label::new(Some("Base ref (optional):"));
    base_label.set_xalign(0.0);

    let base_entry = Entry::new();
    base_entry.set_placeholder_text(Some("HEAD (current branch)"));

    let error_label = Label::new(None);
    error_label.add_css_class("overlay-error");
    error_label.set_xalign(0.0);
    error_label.set_wrap(true);
    error_label.set_visible(false);

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let create_btn = Button::with_label("Create");
    create_btn.add_css_class("suggested-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&create_btn);

    card.append(&title);
    card.append(&dir_subtitle);
    card.append(&branch_label);
    card.append(&branch_entry);
    card.append(&base_label);
    card.append(&base_entry);
    card.append(&error_label);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let creating = Rc::new(Cell::new(false));

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    let creating_cancel = creating.clone();
    cancel_btn.connect_clicked(move |_| {
        if creating_cancel.get() {
            return;
        }
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let err_on_branch = error_label.clone();
    branch_entry.connect_changed(move |_| err_on_branch.set_visible(false));

    let err_on_base = error_label.clone();
    base_entry.connect_changed(move |_| err_on_base.set_visible(false));

    let submit = {
        let overlay = overlay.clone();
        let card = card.clone();
        let branch_entry = branch_entry.clone();
        let base_entry = base_entry.clone();
        let cancel_btn = cancel_btn.clone();
        let create_btn = create_btn.clone();
        let error_label = error_label.clone();
        let creating = creating.clone();
        let mgr = manager.clone();
        let group_dir = PathBuf::from(group_dir);
        let on_created = Rc::new(on_created);

        move || {
            if creating.get() {
                return;
            }
            creating.set(true);
            error_label.set_visible(false);
            branch_entry.set_sensitive(false);
            base_entry.set_sensitive(false);
            cancel_btn.set_sensitive(false);
            create_btn.set_sensitive(false);
            create_btn.set_label("Creating\u{2026}");

            let branch_text = branch_entry.text().to_string();
            let base_text = base_entry.text().to_string();
            let base_dir = mgr.borrow().worktree_base_dir();

            let overlay_cb = overlay.clone();
            let card_cb = card.clone();
            let branch_cb = branch_entry.clone();
            let base_cb = base_entry.clone();
            let cancel_cb = cancel_btn.clone();
            let create_cb = create_btn.clone();
            let err_cb = error_label.clone();
            let creating_cb = creating.clone();
            let mgr_cb = mgr.clone();
            let on_created_cb = on_created.clone();

            crate::worktree::create_worktree_async(
                group_dir.clone(),
                Some(branch_text),
                Some(base_text),
                base_dir,
                move |result| match result {
                    Ok(created) => {
                        overlay_cb.remove_overlay(&card_cb);
                        on_created_cb(created);
                        super::refocus_terminal(&mgr_cb);
                    }
                    Err(err) => {
                        creating_cb.set(false);
                        branch_cb.set_sensitive(true);
                        base_cb.set_sensitive(true);
                        cancel_cb.set_sensitive(true);
                        create_cb.set_sensitive(true);
                        create_cb.set_label("Create");
                        err_cb.set_text(&err);
                        err_cb.set_visible(true);
                        branch_cb.grab_focus();
                    }
                },
            );
        }
    };

    let submit_click = submit.clone();
    create_btn.connect_clicked(move |_| submit_click());

    let submit_branch = submit.clone();
    branch_entry.connect_activate(move |_| submit_branch());

    base_entry.connect_activate(move |_| submit());

    // Escape dismisses when not mid-creation
    let key_controller = EventControllerKey::new();
    key_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let overlay_esc = overlay.clone();
    let card_esc = card.clone();
    let mgr_esc = manager.clone();
    let creating_esc = creating.clone();
    key_controller.connect_key_pressed(move |_, key, _, _| {
        if key == Key::Escape {
            if !creating_esc.get() {
                overlay_esc.remove_overlay(&card_esc);
                super::refocus_terminal(&mgr_esc);
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    card.add_controller(key_controller);

    branch_entry.grab_focus();
}

/// Confirmation overlay shown when closing a tab backed by a managed Git worktree.
/// Inspects dirty/unpushed state asynchronously before presenting.
pub(crate) fn show_close_worktree_overlay<F: Fn() + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    info: crate::worktree::WorktreeInfo,
    on_close_tab: F,
) {
    let overlay = overlay.clone();
    let manager = manager.clone();
    let on_close_tab = Rc::new(on_close_tab);

    crate::worktree::inspect_worktree_status_async(info.clone(), move |status| {
        present_close_worktree_card(&overlay, &manager, info.clone(), status, on_close_tab.clone());
    });
}

fn present_close_worktree_card(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    info: crate::worktree::WorktreeInfo,
    status: crate::worktree::WorktreeStatus,
    on_close_tab: Rc<dyn Fn()>,
) {
    use std::cell::Cell;
    use gtk4::{Box as GtkBox, Button, CheckButton, Label};

    let card = create_overlay_card();
    card.set_width_request(380);

    let title_label = Label::new(Some("Close Worktree Tab"));
    title_label.add_css_class("title-3");
    title_label.set_xalign(0.0);

    let detail_text = if status.exists {
        format!("Branch: {}\n{}", info.branch, manager::display_path(&info.path))
    } else {
        format!(
            "Branch: {}\n{} (directory already removed)",
            info.branch,
            manager::display_path(&info.path)
        )
    };
    let detail_label = Label::new(Some(&detail_text));
    detail_label.set_wrap(true);
    detail_label.set_xalign(0.0);

    card.append(&title_label);
    card.append(&detail_label);

    if let Some(warning) = status.warning_summary() {
        let warn_label = Label::new(Some(&format!("\u{26a0} {warning}")));
        warn_label.add_css_class("overlay-warning");
        warn_label.set_wrap(true);
        warn_label.set_xalign(0.0);
        card.append(&warn_label);
    }

    let delete_branch_check =
        CheckButton::with_label(&format!("Also delete local branch '{}'", info.branch));
    delete_branch_check.set_active(false);
    card.append(&delete_branch_check);

    let error_label = Label::new(None);
    error_label.add_css_class("overlay-error");
    error_label.set_xalign(0.0);
    error_label.set_wrap(true);
    error_label.set_visible(false);
    card.append(&error_label);

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let cancel_btn = Button::with_label("Cancel");
    let keep_btn = Button::with_label("Keep Worktree");
    let remove_btn = Button::with_label("Remove Worktree");
    remove_btn.add_css_class("destructive-action");

    btn_box.append(&cancel_btn);
    btn_box.append(&keep_btn);
    btn_box.append(&remove_btn);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let removing = Rc::new(Cell::new(false));

    let overlay_cancel = overlay.clone();
    let card_cancel = card.clone();
    let mgr_cancel = manager.clone();
    let removing_cancel = removing.clone();
    cancel_btn.connect_clicked(move |_| {
        if removing_cancel.get() {
            return;
        }
        overlay_cancel.remove_overlay(&card_cancel);
        super::refocus_terminal(&mgr_cancel);
    });

    let overlay_keep = overlay.clone();
    let card_keep = card.clone();
    let mgr_keep = manager.clone();
    let on_close_keep = on_close_tab.clone();
    let removing_keep = removing.clone();
    keep_btn.connect_clicked(move |_| {
        if removing_keep.get() {
            return;
        }
        overlay_keep.remove_overlay(&card_keep);
        on_close_keep();
        super::refocus_terminal(&mgr_keep);
    });

    let overlay_rm = overlay.clone();
    let card_rm = card.clone();
    let mgr_rm = manager.clone();
    let cancel_rm = cancel_btn.clone();
    let keep_rm = keep_btn.clone();
    let remove_rm = remove_btn.clone();
    let check_rm = delete_branch_check.clone();
    let err_rm = error_label.clone();
    let removing_rm = removing.clone();
    let info_rm = info;
    let force_remove = status.has_warning();

    remove_btn.connect_clicked(move |_| {
        if removing_rm.get() {
            return;
        }
        removing_rm.set(true);
        err_rm.set_visible(false);
        cancel_rm.set_sensitive(false);
        keep_rm.set_sensitive(false);
        remove_rm.set_sensitive(false);
        check_rm.set_sensitive(false);
        remove_rm.set_label("Removing\u{2026}");

        let delete_branch = check_rm.is_active();
        let overlay_cb = overlay_rm.clone();
        let card_cb = card_rm.clone();
        let mgr_cb = mgr_rm.clone();
        let cancel_cb = cancel_rm.clone();
        let keep_cb = keep_rm.clone();
        let remove_cb = remove_rm.clone();
        let check_cb = check_rm.clone();
        let err_cb = err_rm.clone();
        let removing_cb = removing_rm.clone();
        let on_close_cb = on_close_tab.clone();

        crate::worktree::remove_worktree_async(
            info_rm.clone(),
            force_remove,
            delete_branch,
            move |result| match result {
                Ok(()) => {
                    overlay_cb.remove_overlay(&card_cb);
                    on_close_cb();
                    super::refocus_terminal(&mgr_cb);
                }
                Err(msg) => {
                    removing_cb.set(false);
                    cancel_cb.set_sensitive(true);
                    keep_cb.set_sensitive(true);
                    remove_cb.set_sensitive(true);
                    check_cb.set_sensitive(true);
                    remove_cb.set_label("Remove Worktree");
                    err_cb.set_text(&msg);
                    err_cb.set_visible(true);
                }
            },
        );
    });

    // Escape dismisses when not mid-removal
    let key_controller = EventControllerKey::new();
    key_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let overlay_esc = overlay.clone();
    let card_esc = card.clone();
    let mgr_esc = manager.clone();
    let removing_esc = removing.clone();
    key_controller.connect_key_pressed(move |_, key, _, _| {
        if key == Key::Escape {
            if !removing_esc.get() {
                overlay_esc.remove_overlay(&card_esc);
                super::refocus_terminal(&mgr_esc);
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    card.add_controller(key_controller);

    keep_btn.grab_focus();
}

/// Informational / error overlay with a single OK button.
pub(crate) fn show_info_overlay(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    title: &str,
    message: &str,
) {
    use gtk4::{Box as GtkBox, Button, Label};

    let card = create_overlay_card();

    let title_label = Label::new(Some(title));
    title_label.add_css_class("title-3");
    title_label.set_xalign(0.0);

    let detail_label = Label::new(Some(message));
    detail_label.set_wrap(true);
    detail_label.set_xalign(0.0);

    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_halign(gtk4::Align::End);

    let ok_btn = Button::with_label("OK");
    btn_box.append(&ok_btn);

    card.append(&title_label);
    card.append(&detail_label);
    card.append(&btn_box);

    overlay.add_overlay(&card);

    let overlay_ok = overlay.clone();
    let card_ok = card.clone();
    let mgr_ok = manager.clone();
    ok_btn.connect_clicked(move |_| {
        overlay_ok.remove_overlay(&card_ok);
        super::refocus_terminal(&mgr_ok);
    });

    attach_escape_dismiss(&card, overlay, manager);
    ok_btn.grab_focus();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_working_dir_handles_empty_and_whitespace() {
        assert_eq!(normalize_working_dir("", Some("/home/alice")), None);
        assert_eq!(normalize_working_dir("   \t ", Some("/home/alice")), None);
    }

    #[test]
    fn normalize_working_dir_expands_tilde_and_strips_trailing_slashes() {
        assert_eq!(
            normalize_working_dir("~", Some("/home/alice")),
            Some("/home/alice".to_string())
        );
        assert_eq!(
            normalize_working_dir("~/projects/app/", Some("/home/alice")),
            Some("/home/alice/projects/app".to_string())
        );
        assert_eq!(
            normalize_working_dir("  ~/projects/app///  ", Some("/home/alice/")),
            Some("/home/alice/projects/app".to_string())
        );
        assert_eq!(
            normalize_working_dir("/", Some("/home/alice")),
            Some("/".to_string())
        );
        assert_eq!(
            normalize_working_dir("///", Some("/home/alice")),
            Some("/".to_string())
        );
        assert_eq!(
            normalize_working_dir("/var/tmp/", None),
            Some("/var/tmp".to_string())
        );
    }

    #[test]
    fn validate_and_resolve_existing_dir_checks_filesystem() {
        let tmp = tempfile::tempdir().unwrap();
        let tmp_str = tmp.path().to_str().unwrap();

        assert_eq!(validate_dir_input("", None), Ok(None));
        assert_eq!(validate_dir_input(tmp_str, None), Ok(Some(tmp_str.to_string())));
        assert_eq!(resolve_existing_dir(Some(tmp_str)), Some(tmp_str.to_string()));
        assert_eq!(resolve_existing_dir(None), None);

        let missing = format!("{tmp_str}/does-not-exist");
        assert!(validate_dir_input(&missing, None).is_err());
        assert_eq!(resolve_existing_dir(Some(&missing)), None);
    }
}
