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

fn scale_font_px(base: f64, zoom: f64) -> String {
    let scaled = (base * zoom).max(1.0);
    let rounded = (scaled * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 {
        format!("{}px", rounded.round() as i32)
    } else {
        format!("{rounded:.1}px")
    }
}

fn scale_int_px(base: f64, zoom: f64) -> String {
    format!("{}px", (base * zoom).round().max(1.0) as i32)
}

pub fn generate_css(s: &ColorScheme, zoom: f64) -> String {
    let zoom = crate::config::clamp_zoom(zoom);
    let zoom_pct = (zoom * 100.0).round() as i32;

    let fs_9 = scale_font_px(9.0, zoom);
    let fs_10 = scale_font_px(10.0, zoom);
    let fs_11 = scale_font_px(11.0, zoom);
    let fs_12 = scale_font_px(12.0, zoom);
    let fs_13 = scale_font_px(13.0, zoom);
    let fs_14 = scale_font_px(14.0, zoom);

    let pad_2 = scale_int_px(2.0, zoom);
    let pad_4 = scale_int_px(4.0, zoom);
    let pad_6 = scale_int_px(6.0, zoom);
    let pad_8 = scale_int_px(8.0, zoom);
    let pad_12 = scale_int_px(12.0, zoom);

    let sz_16 = scale_int_px(16.0, zoom);
    let sz_20 = scale_int_px(20.0, zoom);

    let rad_4 = scale_int_px(4.0, zoom);
    let rad_6 = scale_int_px(6.0, zoom);
    let rad_8 = scale_int_px(8.0, zoom);

    format!(
r#"/* seemux — generated theme: {name} */

window {{
    background-color: {window_bg};
}}

.sidebar {{
    background-color: {sidebar_bg};
    padding: {pad_6} 0;
    font-size: {zoom_pct}%;
}}

paned > separator {{
    background-color: {separator};
}}

paned > separator:hover {{
    background-color: {text_muted};
}}

.tab-row {{
    padding: {pad_8} {pad_12};
    border-radius: {rad_6};
    margin: {pad_2} {pad_6};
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

.tab-row .active-indicator {{
    background-color: transparent;
    min-width: 3px;
    border-radius: 2px;
    transition: background-color 200ms ease;
}}

.tab-row.active .active-indicator {{
    background-color: {accent};
}}

.tab-folder-icon {{
    color: {text_muted};
    font-size: {fs_12};
}}

.tab-row.active .tab-folder-icon {{
    color: {text_secondary};
}}

.tab-title {{
    color: {text_primary};
    font-size: {fs_13};
    font-weight: 500;
}}

.tab-row:not(.active) .tab-title {{
    color: {text_secondary};
}}

.tab-branch {{
    font-size: {fs_10};
    color: {text_muted};
}}

.tab-pr {{
    font-size: {fs_10};
    color: {accent};
}}

.tab-pr.tab-pr--ctrl-hover {{
    text-decoration: underline;
}}

.tab-index {{
    font-size: {fs_10};
    font-weight: 700;
    min-width: {sz_16};
    min-height: {sz_16};
    border-radius: {rad_4};
    padding: 0 {pad_4};
    color: {text_muted};
}}

.tab-close-btn {{
    opacity: 0;
    padding: {pad_2};
    min-width: {sz_20};
    min-height: {sz_20};
    border-radius: {rad_4};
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
    font-size: {fs_9};
    font-weight: 700;
    min-width: {sz_16};
    min-height: {sz_16};
    border-radius: {rad_8};
    padding: 0 {pad_4};
}}

.tab-row.active .notification-badge {{
    background-color: rgba(255, 255, 255, 0.25);
    color: {text_primary};
}}

.status-pill {{
    font-size: {fs_10};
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
    font-size: {fs_11};
    font-style: italic;
}}

.tab-rename-entry {{
    padding: 0 {pad_4};
    min-height: {sz_20};
    font-size: {fs_13};
    background-color: {separator};
    color: {text_primary};
    border: 1px solid {accent};
    border-radius: {rad_4};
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
    margin-top: {pad_4};
}}

.tab-group-header {{
    padding: {pad_4} {pad_12};
}}

.group-toggle {{
    min-width: {sz_16};
    min-height: {sz_16};
    padding: 0;
    background: none;
    border: none;
    color: {text_muted};
    font-size: {fs_10};
}}

.group-name {{
    font-size: {fs_11};
    font-weight: 600;
    letter-spacing: 0.5px;
    color: {text_muted};
}}

.group-add-btn {{
    min-width: {sz_20};
    min-height: {sz_20};
    padding: 0;
    background: none;
    border: none;
    color: {text_muted};
    font-size: {fs_14};
}}

.group-add-btn:hover {{
    color: {text_primary};
}}

.sidebar-action-btn {{
    margin: {pad_4} {pad_8};
    padding: {pad_4};
    border-radius: {rad_4};
    border: none;
    color: {text_muted};
    background: none;
    font-size: {fs_11};
}}

.sidebar-action-btn:hover {{
    color: {text_secondary};
    background-color: {surface_hover};
}}

.sidebar-section-title {{
    font-size: {fs_10};
    font-weight: 700;
    text-transform: uppercase;
    color: {text_muted};
    padding: {pad_8} {pad_12} {pad_4};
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
    padding: {pad_4} {pad_8} 0 0;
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
        let css = generate_css(&DRACULA, 1.0);
        assert!(css.contains("#282a36")); // window_bg
        assert!(css.contains("#bd93f9")); // accent
        assert!(css.contains("#ff5555")); // status_error
    }

    #[test]
    fn generate_css_scales_sidebar_fonts() {
        let default_css = generate_css(&CATPPUCCIN_MOCHA, 1.0);
        assert!(default_css.contains("font-size: 100%;"));
        assert!(default_css.contains("font-size: 13px;"));

        let zoomed_css = generate_css(&CATPPUCCIN_MOCHA, 1.5);
        assert!(zoomed_css.contains("font-size: 150%;"));
        assert!(zoomed_css.contains("font-size: 19.5px;")); // 13 * 1.5
        assert!(zoomed_css.contains("font-size: 15px;")); // 10 * 1.5

        let shrunk_css = generate_css(&CATPPUCCIN_MOCHA, 0.5);
        assert!(shrunk_css.contains("font-size: 50%;"));
        assert!(shrunk_css.contains("font-size: 6.5px;")); // 13 * 0.5
    }
}
