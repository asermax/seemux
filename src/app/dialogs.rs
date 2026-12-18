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

pub(crate) fn show_new_group_overlay<F: Fn(String, Option<String>) + 'static>(
    overlay: &Overlay,
    manager: &Rc<RefCell<SessionManager>>,
    on_create: F,
) {
    use gtk4::{Box as GtkBox, Button, Entry, Label};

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

            on_create(name, working_dir);
            overlay.remove_overlay(&card);
            super::refocus_terminal(&mgr);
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
