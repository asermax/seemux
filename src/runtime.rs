use std::path::PathBuf;

const BASE_APP_ID: &str = "com.asermax.seemux";
const BASE_NAME: &str = "seemux";

/// Sanitize a raw instance name, preserving only `[a-zA-Z0-9_-]`.
/// Returns `None` if empty after sanitization.
fn sanitize_instance(raw: &str) -> Option<String> {
    let sanitized: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();

    if sanitized.is_empty() {
        None
    } else {
        Some(sanitized)
    }
}

/// Format the directory/service name for an optional sanitized instance name.
fn format_dir_name(instance: Option<&str>) -> String {
    match instance {
        Some(inst) if !inst.is_empty() => format!("{BASE_NAME}-{inst}"),
        _ => BASE_NAME.to_string(),
    }
}

/// Format the GTK/D-Bus application ID for an optional sanitized instance name.
/// Ensures the trailing segment starts with an ASCII letter or `_` to satisfy
/// `g_application_id_is_valid`.
fn format_app_id(instance: Option<&str>) -> String {
    match instance {
        Some(inst) if !inst.is_empty() => {
            let needs_prefix = inst
                .chars()
                .next()
                .is_some_and(|c| !c.is_ascii_alphabetic() && c != '_');
            if needs_prefix {
                format!("{BASE_APP_ID}._{inst}")
            } else {
                format!("{BASE_APP_ID}.{inst}")
            }
        }
        _ => BASE_APP_ID.to_string(),
    }
}

/// Format the main window title for an optional sanitized instance name.
fn format_window_title(instance: Option<&str>) -> String {
    match instance {
        Some(inst) if !inst.is_empty() => format!("{BASE_NAME} ({inst})"),
        _ => BASE_NAME.to_string(),
    }
}

/// Return the sanitized `SEEMUX_INSTANCE` name, if set and non-empty.
pub fn instance_name() -> Option<String> {
    std::env::var("SEEMUX_INSTANCE")
        .ok()
        .as_deref()
        .and_then(sanitize_instance)
}

/// Return the instance-scoped directory/service name (`"seemux"` or `"seemux-<inst>"`).
pub fn dir_name() -> String {
    format_dir_name(instance_name().as_deref())
}

/// Return the GTK application ID (`"com.asermax.seemux"` or `"com.asermax.seemux.<inst>"`).
pub fn app_id() -> String {
    format_app_id(instance_name().as_deref())
}

/// Return the window title (`"seemux"` or `"seemux (<inst>)"`).
pub fn window_title() -> String {
    format_window_title(instance_name().as_deref())
}

/// Return the seemux runtime directory: `$XDG_RUNTIME_DIR/<dir_name()>`.
pub fn runtime_dir() -> PathBuf {
    let dir = dir_name();
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(base) if !base.is_empty() => PathBuf::from(base).join(&dir),
        _ => PathBuf::from(format!("/tmp/{dir}-{}", unsafe { libc::getuid() })),
    }
}

/// Deploy the tmux shim binary to `$XDG_RUNTIME_DIR/seemux/bin/tmux`.
/// The shim binary is expected next to the main seemux binary.
pub fn deploy_tmux_shim() {
    let bin_dir = runtime_dir().join("bin");
    let _ = std::fs::create_dir_all(&bin_dir);

    let target = bin_dir.join("tmux");

    let Ok(exe) = std::env::current_exe() else { return };

    let shim_source = exe.parent()
        .map(|p| p.join("seemux-tmux-shim"))
        .unwrap_or_default();

    if shim_source.exists() {
        let _ = std::fs::remove_file(&target);

        if std::os::unix::fs::symlink(&shim_source, &target).is_err() {
            let _ = std::fs::copy(&shim_source, &target);
        }
    } else {
        eprintln!(
            "agent_teams_shim enabled but shim binary not found at {}",
            shim_source.display(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_instance_accepts_valid_names() {
        assert_eq!(sanitize_instance("v2"), Some("v2".to_string()));
        assert_eq!(sanitize_instance("my-dev_1"), Some("my-dev_1".to_string()));
    }

    #[test]
    fn sanitize_instance_strips_invalid_chars_and_rejects_empty() {
        assert_eq!(sanitize_instance(""), None);
        assert_eq!(sanitize_instance("   "), None);
        assert_eq!(sanitize_instance("///..."), None);
        assert_eq!(sanitize_instance("a/b.c"), Some("abc".to_string()));
        assert_eq!(sanitize_instance("dev!@#2"), Some("dev2".to_string()));
    }

    #[test]
    fn format_dir_name_uses_default_or_instance_suffix() {
        assert_eq!(format_dir_name(None), "seemux");
        assert_eq!(format_dir_name(Some("")), "seemux");
        assert_eq!(format_dir_name(Some("v2")), "seemux-v2");
        assert_eq!(format_dir_name(Some("my-dev_1")), "seemux-my-dev_1");
    }

    #[test]
    fn format_app_id_handles_default_and_leading_non_alpha() {
        assert_eq!(format_app_id(None), "com.asermax.seemux");
        assert_eq!(format_app_id(Some("")), "com.asermax.seemux");
        assert_eq!(format_app_id(Some("v2")), "com.asermax.seemux.v2");
        assert_eq!(format_app_id(Some("my-dev_1")), "com.asermax.seemux.my-dev_1");
        assert_eq!(format_app_id(Some("_v2")), "com.asermax.seemux._v2");
        assert_eq!(format_app_id(Some("2")), "com.asermax.seemux._2");
        assert_eq!(format_app_id(Some("-dev")), "com.asermax.seemux._-dev");
    }

    #[test]
    fn format_window_title_handles_default_and_instance() {
        assert_eq!(format_window_title(None), "seemux");
        assert_eq!(format_window_title(Some("")), "seemux");
        assert_eq!(format_window_title(Some("v2")), "seemux (v2)");
        assert_eq!(format_window_title(Some("my-dev_1")), "seemux (my-dev_1)");
    }
}
