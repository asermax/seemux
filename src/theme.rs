pub const TAB_COLOR_COUNT: usize = 8;

/// Return the CSS class name for a tab's palette color slot (`tab-color-0` .. `tab-color-7`).
pub fn tab_color_class(index: usize) -> String {
    format!("tab-color-{}", index % TAB_COLOR_COUNT)
}

pub struct ColorScheme {
    pub name: &'static str,

    // Terminal colors
    pub terminal_fg: &'static str,
    pub terminal_bg: &'static str,
    pub palette: [&'static str; 16],

    // UI colors
    pub window_bg: &'static str,
    pub sidebar_bg: &'static str,
    pub accent: &'static str,
    pub tab_colors: [&'static str; TAB_COLOR_COUNT],
    pub text_primary: &'static str,
    pub text_secondary: &'static str,
    pub text_muted: &'static str,
    pub separator: &'static str,
    pub surface_hover: &'static str,
    pub surface_active: &'static str,

    // Status colors
    pub status_running: &'static str,
    pub status_needs_input: &'static str,
    pub status_error: &'static str,
    pub status_completed: &'static str,
    pub status_idle: &'static str,
}

pub static CATPPUCCIN_MOCHA: ColorScheme = ColorScheme {
    name: "catppuccin-mocha",

    terminal_fg: "#cdd6f4",
    terminal_bg: "#1e1e2e",
    palette: [
        "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af",
        "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de",
        "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af",
        "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
    ],

    window_bg: "#1e1e2e",
    sidebar_bg: "#181825",
    accent: "#89b4fa",
    tab_colors: [
        "#89b4fa", // blue
        "#a6e3a1", // green
        "#fab387", // peach
        "#cba6f7", // mauve
        "#94e2d5", // teal
        "#f38ba8", // red/pink
        "#f9e2af", // yellow
        "#74c7ec", // sapphire
    ],
    text_primary: "#cdd6f4",
    text_secondary: "#a6adc8",
    text_muted: "#585b70",
    separator: "#313244",
    surface_hover: "rgba(255, 255, 255, 0.05)",
    surface_active: "rgba(255, 255, 255, 0.08)",

    status_running: "#89b4fa",
    status_needs_input: "#fab387",
    status_error: "#f38ba8",
    status_completed: "#a6e3a1",
    status_idle: "#6c7086",
};

pub static DRACULA: ColorScheme = ColorScheme {
    name: "dracula",

    terminal_fg: "#f8f8f2",
    terminal_bg: "#282a36",
    palette: [
        "#21222c", "#ff5555", "#50fa7b", "#f1fa8c",
        "#bd93f9", "#ff79c6", "#8be9fd", "#f8f8f2",
        "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5",
        "#d6acff", "#ff92df", "#a4ffff", "#ffffff",
    ],

    window_bg: "#282a36",
    sidebar_bg: "#21222c",
    accent: "#bd93f9",
    tab_colors: [
        "#bd93f9", // purple
        "#50fa7b", // green
        "#ffb86c", // orange
        "#8be9fd", // cyan
        "#ff79c6", // pink
        "#f1fa8c", // yellow
        "#ff5555", // red
        "#d6acff", // lavender
    ],
    text_primary: "#f8f8f2",
    text_secondary: "#bfbfbf",
    text_muted: "#6272a4",
    separator: "#44475a",
    surface_hover: "rgba(255, 255, 255, 0.05)",
    surface_active: "rgba(255, 255, 255, 0.1)",

    status_running: "#bd93f9",
    status_needs_input: "#ffb86c",
    status_error: "#ff5555",
    status_completed: "#50fa7b",
    status_idle: "#6272a4",
};

static SCHEMES: &[&ColorScheme] = &[&CATPPUCCIN_MOCHA, &DRACULA];

pub fn get_scheme(name: &str) -> &'static ColorScheme {
    SCHEMES.iter()
        .find(|s| s.name == name)
        .unwrap_or(&&CATPPUCCIN_MOCHA)
}

pub fn generate_css(s: &ColorScheme) -> String {
    let mut tab_color_rules = String::new();
    for (i, color) in s.tab_colors.iter().enumerate() {
        tab_color_rules.push_str(&format!(
r#"
.tab-row.tab-color-{i}.active {{
    background-color: alpha({color}, 0.14);
}}

.tab-row.tab-color-{i}.active .active-indicator {{
    background-color: {color};
}}

.tab-row.tab-color-{i}.split-visible:not(.active) {{
    background-color: alpha({color}, 0.08);
}}

.tab-row.tab-color-{i}.split-visible:not(.active) .active-indicator {{
    background-color: alpha({color}, 0.55);
}}

.tab-row.tab-color-{i}:not(.active):not(.split-visible) .active-indicator {{
    background-color: alpha({color}, 0.25);
}}

.session-slot.tab-color-{i} {{
    border-color: alpha({color}, 0.35);
}}

.session-slot.tab-color-{i} .session-slot-header {{
    border-top: 2px solid alpha({color}, 0.45);
}}

.session-slot.tab-color-{i}.session-slot--focused {{
    border-color: {color};
}}

.session-slot.tab-color-{i}.session-slot--focused .session-slot-header {{
    border-top: 2px solid {color};
    background-color: alpha({color}, 0.12);
}}

.session-slot.tab-color-{i}.session-slot--focused .session-slot-title {{
    color: {color};
}}
"#
        ));
    }

    format!(
r#"/* seemux — generated theme: {name} */

window {{
    background-color: {window_bg};
}}

.sidebar {{
    background-color: {sidebar_bg};
    padding: 6px 0;
}}

paned > separator {{
    background-color: {separator};
}}

paned > separator:hover {{
    background-color: {text_muted};
}}

.tab-row {{
    padding: 8px 12px;
    border-radius: 6px;
    margin: 2px 6px;
    transition: background-color 150ms ease, margin 150ms ease;
}}

.tab-row.drop-before {{
    margin-top: 36px;
    background-color: transparent;
}}

.tab-row.drop-after {{
    margin-bottom: 36px;
    background-color: transparent;
}}

.tab-row:hover:not(.drop-before):not(.drop-after) {{
    background-color: {surface_hover};
}}

.tab-row.active {{
    background-color: {surface_active};
}}

.tab-row.split-visible:not(.active) {{
    background-color: {surface_hover};
}}

.tab-row .active-indicator {{
    background-color: transparent;
    min-width: 3px;
    border-radius: 2px;
    transition: background-color 200ms ease;
}}

.tab-row.active .active-indicator {{
    background-color: {accent};
}}

.tab-row.split-visible:not(.active) .active-indicator {{
    background-color: alpha({accent}, 0.45);
}}

.tab-folder-icon {{
    color: {text_muted};
    font-size: 12px;
}}

.tab-row.active .tab-folder-icon {{
    color: {text_secondary};
}}

.tab-title {{
    color: {text_primary};
    font-size: 13px;
    font-weight: 500;
}}

.tab-row:not(.active) .tab-title {{
    color: {text_secondary};
}}

.tab-branch {{
    font-size: 10px;
    color: {text_muted};
}}

.tab-pr {{
    font-size: 10px;
    color: {accent};
}}

.tab-pr.tab-pr--ctrl-hover {{
    text-decoration: underline;
}}

.tab-index {{
    font-size: 10px;
    font-weight: 700;
    min-width: 16px;
    min-height: 16px;
    border-radius: 4px;
    padding: 0 4px;
    color: {text_muted};
}}

.tab-close-btn {{
    opacity: 0;
    padding: 2px;
    min-width: 20px;
    min-height: 20px;
    border-radius: 4px;
    border: none;
    background: none;
    transition: opacity 150ms ease, background-color 150ms ease;
}}

.tab-row:hover .tab-close-btn {{
    opacity: 0.5;
}}

.tab-close-btn:hover {{
    opacity: 1;
    background-color: {surface_hover};
}}

.notification-badge {{
    background-color: {accent};
    color: {sidebar_bg};
    font-size: 9px;
    font-weight: 700;
    min-width: 16px;
    min-height: 16px;
    border-radius: 8px;
    padding: 0 4px;
}}

.tab-row.active .notification-badge {{
    background-color: rgba(255, 255, 255, 0.25);
    color: {text_primary};
}}

.status-pill {{
    font-size: 10px;
    font-weight: 500;
    padding: 0;
}}

.status-pill--running {{
    color: {status_running};
}}

.status-pill--needs-input {{
    color: {status_needs_input};
}}

.status-pill--error {{
    color: {status_error};
}}

.status-pill--completed {{
    color: {status_completed};
}}

.status-pill--idle {{
    color: {status_idle};
}}

.tab-notification-preview {{
    color: {text_muted};
    font-size: 11px;
    font-style: italic;
}}

.tab-rename-entry {{
    padding: 0 4px;
    min-height: 20px;
    font-size: 13px;
    background-color: {separator};
    color: {text_primary};
    border: 1px solid {accent};
    border-radius: 4px;
}}

list row {{
    background: none;
    padding: 0;
}}

list row:selected {{
    background: none;
}}

/* Tab groups */

.tab-group {{
    margin-top: 4px;
}}

.tab-group-header {{
    padding: 4px 12px;
}}

.group-toggle {{
    min-width: 16px;
    min-height: 16px;
    padding: 0;
    background: none;
    border: none;
    color: {text_muted};
    font-size: 10px;
}}

.group-name {{
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.5px;
    color: {text_muted};
}}

.group-add-btn {{
    min-width: 20px;
    min-height: 20px;
    padding: 0;
    background: none;
    border: none;
    color: {text_muted};
    font-size: 14px;
}}

.group-add-btn:hover {{
    color: {text_primary};
}}

.sidebar-action-btn {{
    margin: 4px 8px;
    padding: 4px;
    border-radius: 4px;
    border: none;
    color: {text_muted};
    background: none;
    font-size: 11px;
}}

.sidebar-action-btn:hover {{
    color: {text_secondary};
    background-color: {surface_hover};
}}

.sidebar-section-title {{
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    color: {text_muted};
    padding: 8px 12px 4px;
    letter-spacing: 1px;
}}

/* Drag and drop */

.tab-row.dragging {{
    opacity: 0.4;
}}

.drop-target-highlight {{
    background-color: alpha({accent}, 0.15);
    border-radius: 6px;
}}

.tab-group.dragging {{
    opacity: 0.4;
}}

.tab-group.drop-after-group {{
    margin-bottom: 24px;
    transition: margin 150ms ease;
}}

.tab-group.drop-before-group {{
    margin-top: 24px;
    transition: margin 150ms ease;
}}

/* Dropdown */

window.dropdown-window {{
    background-color: transparent;
}}

.dropdown-border {{
    background-color: {window_bg};
    border: 2px solid {accent};
    border-top: none;
    border-radius: 0 0 8px 8px;
}}

.overlay-card {{
    background-color: {sidebar_bg};
    border: 2px solid {accent};
    border-radius: 8px;
    padding: 16px;
}}

/* Context menu */

popover.menu contents {{
    min-width: 180px;
    padding: 4px;
}}

popover.menu modelbutton {{
    min-height: 28px;
    padding: 4px 8px;
}}

/* Sidebar collapse */

.sidebar-header-row {{
    padding: 4px 8px 0 0;
}}

.sidebar-collapsed {{
    padding: 2px 0;
}}

.collapsed-dot {{
    margin: 0;
}}

paned.sidebar-locked > separator {{
    min-width: 0;
    opacity: 0;
}}

/* Multi-session split screen */

.session-slot {{
    border: 1px solid {separator};
}}

.session-slot--focused {{
    border: 1px solid {accent};
}}

.session-slot-header {{
    background-color: {sidebar_bg};
    border-bottom: 1px solid {separator};
    padding: 2px 8px;
    min-height: 22px;
}}

.session-slot-title {{
    color: {text_secondary};
    font-size: 11px;
    font-weight: 500;
}}

.session-slot--focused .session-slot-title {{
    color: {text_primary};
}}

.session-slot-close-btn {{
    padding: 0 4px;
    min-width: 18px;
    min-height: 18px;
    border-radius: 4px;
    border: none;
    background: none;
    color: {text_muted};
    font-size: 12px;
}}

.session-slot-close-btn:hover {{
    color: {text_primary};
    background-color: {surface_hover};
}}
{tab_color_rules}
"#,
        name = s.name,
        window_bg = s.window_bg,
        sidebar_bg = s.sidebar_bg,
        separator = s.separator,
        text_muted = s.text_muted,
        surface_hover = s.surface_hover,
        surface_active = s.surface_active,
        accent = s.accent,
        text_primary = s.text_primary,
        text_secondary = s.text_secondary,
        status_running = s.status_running,
        status_needs_input = s.status_needs_input,
        status_error = s.status_error,
        status_completed = s.status_completed,
        status_idle = s.status_idle,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_scheme_returns_catppuccin_by_default() {
        let scheme = get_scheme("nonexistent");
        assert_eq!(scheme.name, "catppuccin-mocha");
    }

    #[test]
    fn get_scheme_returns_dracula() {
        let scheme = get_scheme("dracula");
        assert_eq!(scheme.name, "dracula");
        assert_eq!(scheme.terminal_bg, "#282a36");
    }

    #[test]
    fn generate_css_contains_scheme_colors() {
        let css = generate_css(&DRACULA);
        assert!(css.contains("#282a36")); // window_bg
        assert!(css.contains("#bd93f9")); // accent
        assert!(css.contains("#ff5555")); // status_error
    }

    #[test]
    fn generate_css_includes_per_tab_palette_classes() {
        let css = generate_css(&CATPPUCCIN_MOCHA);
        for i in 0..TAB_COLOR_COUNT {
            assert!(css.contains(&format!(".tab-row.tab-color-{i}.active")));
            assert!(css.contains(&format!(".session-slot.tab-color-{i}.session-slot--focused")));
        }
        assert_eq!(tab_color_class(0), "tab-color-0");
        assert_eq!(tab_color_class(TAB_COLOR_COUNT + 2), "tab-color-2");
    }
}
