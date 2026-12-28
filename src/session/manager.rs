use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Button, GestureClick, Label, Orientation, Paned, Stack, Widget};

use crate::config::{Config, SavedSession, SessionState};
use crate::notifications::{Notification, NotificationStore};
use crate::session::split_layout::{
    SelectOutcome, SessionSplitLayout, SplitOrientation, SplitOutcome, ViewportNode,
};
use crate::session::{Session, SessionStatus};
use crate::sidebar::Sidebar;
use crate::terminal::{Direction, VteTerminal, SplitView};

const MULTI_SPLIT_PAGE: &str = "__multi_session_split__";

enum SpawnAction<'a> {
    Shell,
    Command(&'a [&'a str]),
}

const CARBONYL_NOT_FOUND: &str = "Carbonyl is not installed. Install it with:\nnpm install -g carbonyl";
/// Base port for Carbonyl's CDP debug endpoint. Well above typical service ports.
const DEBUG_PORT_BASE: u16 = 19300;

/// Result of a single CDP poll request from the background thread.
struct PollResult {
    url: String,
    title: Option<String>,
}

/// Per-pane runtime state for browser panes (not serialized directly).
pub(crate) struct BrowserPaneState {
    pub url: String,
    pub page_title: Option<String>,
    pub debug_port: u16,
    poll_timer: Option<glib::SourceId>,
    poll_rx: Option<std::sync::mpsc::Receiver<PollResult>>,
    stop_poll: Option<Arc<AtomicBool>>,
    pub created_at: std::time::Instant,
}

impl BrowserPaneState {
    fn new(url: String, page_title: Option<String>, debug_port: u16) -> Self {
        Self {
            url,
            page_title,
            debug_port,
            poll_timer: None,
            poll_rx: None,
            stop_poll: None,
            created_at: std::time::Instant::now(),
        }
    }
}

/// Normalize a URL: trim whitespace, return None if empty, prepend https:// if no scheme.
pub(crate) fn normalize_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        Some(trimmed.to_string())
    } else {
        Some(format!("https://{trimmed}"))
    }
}

/// Check whether the Carbonyl browser binary is available on PATH (result cached).
pub(crate) fn carbonyl_available() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static CACHED: AtomicBool = AtomicBool::new(false);
    static CHECKED: AtomicBool = AtomicBool::new(false);

    if CHECKED.load(Ordering::Relaxed) {
        return CACHED.load(Ordering::Relaxed);
    }

    let available = std::process::Command::new("which")
        .arg("carbonyl")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    CACHED.store(available, Ordering::Relaxed);
    CHECKED.store(true, Ordering::Relaxed);
    available
}

/// Extract the filesystem path from a `file://[host]/path` URI.
pub(crate) fn path_from_file_uri(uri: &str) -> Option<String> {
    let (path, _host) = glib::filename_from_uri(uri).ok()?;
    Some(path.to_string_lossy().to_string())
}

/// Extract the last path component (folder name) from a path.
fn folder_name(path: &str) -> &str {
    match path.rsplit('/').next() {
        Some(name) if !name.is_empty() => name,
        _ => path,
    }
}

/// Asynchronously detect the git branch and PR for a directory, updating the sidebar.
fn detect_branch_and_pr(cwd: &str, sidebar: &Rc<Sidebar>, session_id: &str) {
    let sidebar = sidebar.clone();
    let sid = session_id.to_string();

    crate::git::detect_branch_async(cwd, {
        let cwd = cwd.to_string();

        move |branch| {
            sidebar.update_branch(&sid, branch.as_deref());

            if let Some(ref branch_name) = branch {
                let sidebar = sidebar.clone();
                let sid = sid.clone();

                crate::git::detect_pr_async(&cwd, branch_name, move |pr_info| {
                    let pr = pr_info.as_ref()
                        .map(|info| (info.number.to_string(), info.url.clone()));

                    sidebar.update_pr(
                        &sid,
                        pr.as_ref().map(|(n, u)| (n.as_str(), u.as_str())),
                    );
                });
            } else {
                sidebar.update_pr(&sid, None);
            }
        }
    });
}

/// Detect shell-generated titles like `user@hostname:/path` or `user@hostname:~`.
fn is_shell_title(title: &str) -> bool {
    let Some(colon_pos) = title.find(':') else { return false };
    let before_colon = &title[..colon_pos];
    let after_colon = &title[colon_pos + 1..];

    before_colon.contains('@') && (after_colon.starts_with('/') || after_colon.starts_with('~'))
}

/// Replace the `$HOME` prefix with `~` for display.
pub(crate) fn display_path(path: &str) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let home = home.to_string_lossy();

        if let Some(rest) = path.strip_prefix(home.as_ref()) {
            return format!("~{rest}");
        }
    }

    path.to_string()
}

/// Compute the next or previous index in a circular list.
fn circular_offset(pos: usize, len: usize, forward: bool) -> usize {
    circular_offset_by(pos, len, 1, forward)
}

/// Compute an offset index in a circular list.
fn circular_offset_by(pos: usize, len: usize, offset: usize, forward: bool) -> usize {
    if forward { (pos + offset) % len } else { (pos + len - offset) % len }
}

/// Find the next session ID (circularly) matching a predicate.
fn find_adjacent_matching(
    ordered: &[String],
    active_id: &str,
    forward: bool,
    predicate: impl Fn(&str) -> bool,
) -> Option<String> {
    let pos = ordered.iter().position(|id| id == active_id)?;
    let len = ordered.len();

    for i in 1..len {
        let idx = circular_offset_by(pos, len, i, forward);

        if predicate(&ordered[idx]) {
            return Some(ordered[idx].clone());
        }
    }

    None
}

pub struct SessionManager {
    sessions: Vec<Session>,
    split_views: HashMap<String, SplitView>,
    active_id: Option<String>,
    stack: Stack,
    sidebar: Rc<Sidebar>,
    config: Rc<RefCell<Config>>,
    notification_store: Rc<RefCell<NotificationStore>>,
    on_empty: Option<Box<dyn Fn()>>,
    on_state_changed: Option<Rc<dyn Fn()>>,
    /// Shared CWD tracking — updated by terminal CWD signal, read at save time
    session_cwds: Rc<RefCell<HashMap<String, String>>>,
    /// Per-pane browser state — URL, title, debug port, poll timer
    browser_panes: Rc<RefCell<HashMap<String, BrowserPaneState>>>,
    /// Next available CDP debug port (incremented per browser pane, starts at DEBUG_PORT_BASE)
    next_debug_port: Cell<u16>,
    /// Callback fired when a browser pane crashes shortly after creation.
    on_browser_error: Option<Rc<dyn Fn(String)>>,
    socket_path: PathBuf,
    /// Per-session bell debounce — tracks last bell timestamp (unix seconds)
    bell_timestamps: Rc<RefCell<HashMap<String, i64>>>,
    /// Multi-session split screen layout (tracks visible session slots + focused slot)
    split_layout: SessionSplitLayout,
    /// Active slot wrapper boxes while in multi-session split mode (`session_id -> slot box`)
    slot_containers: HashMap<String, gtk4::Box>,
    /// Active slot header title labels while in multi-session split mode (`session_id -> label`)
    slot_title_labels: Rc<RefCell<HashMap<String, Label>>>,
    /// Weak self-handle used by split slot header buttons/clicks
    self_weak: Weak<RefCell<SessionManager>>,
    /// Round-robin counter assigning each new session a distinct palette color index
    next_color_index: Cell<usize>,
}

impl SessionManager {
    pub fn new(
        stack: Stack,
        sidebar: Rc<Sidebar>,
        socket_path: PathBuf,
        config: Rc<RefCell<Config>>,
        notification_store: Rc<RefCell<NotificationStore>>,
    ) -> Rc<RefCell<Self>> {
        let mgr = Rc::new(RefCell::new(Self {
            sessions: Vec::new(),
            split_views: HashMap::new(),
            active_id: None,
            stack,
            sidebar,
            config,
            notification_store,
            on_empty: None,
            on_state_changed: None,
            session_cwds: Rc::new(RefCell::new(HashMap::new())),
            browser_panes: Rc::new(RefCell::new(HashMap::new())),
            next_debug_port: Cell::new(DEBUG_PORT_BASE),
            on_browser_error: None,
            socket_path,
            bell_timestamps: Rc::new(RefCell::new(HashMap::new())),
            split_layout: SessionSplitLayout::new(),
            slot_containers: HashMap::new(),
            slot_title_labels: Rc::new(RefCell::new(HashMap::new())),
            self_weak: Weak::new(),
            next_color_index: Cell::new(0),
        }));

        mgr.borrow_mut().self_weak = Rc::downgrade(&mgr);
        mgr
    }

    pub fn set_on_empty<F: Fn() + 'static>(&mut self, f: F) {
        self.on_empty = Some(Box::new(f));
    }

    pub fn set_on_state_changed<F: Fn() + 'static>(&mut self, f: F) {
        self.on_state_changed = Some(Rc::new(f));
    }

    pub fn update_session_cwd(&mut self, session_id: &str, cwd: &str) {
        if let Some(split_view) = self.split_views.get(session_id) {
            let pane_id = split_view.focused_pane_id();
            self.session_cwds.borrow_mut().insert(pane_id, cwd.to_string());
            self.sidebar.update_cwd(session_id, folder_name(cwd), &display_path(cwd));
            detect_branch_and_pr(cwd, &self.sidebar, session_id);
        }
    }

    pub fn set_on_browser_error<F: Fn(String) + 'static>(&mut self, f: F) {
        self.on_browser_error = Some(Rc::new(f));
    }

    fn notify_state_changed(&self) {
        if let Some(ref callback) = self.on_state_changed {
            callback();
        }
    }

    /// Allocate a unique CDP debug port for a browser pane.
    fn allocate_debug_port(&self) -> u16 {
        let port = self.next_debug_port.get();
        self.next_debug_port.set(port + 1);
        port
    }

    /// Allocate a CDP debug port and spawn carbonyl in `terminal` for `url`.
    ///
    /// Returns the allocated port so the caller can register browser pane state
    /// and start URL polling.
    fn spawn_carbonyl_for(&self, terminal: &VteTerminal, session_id: &str, url: &str) -> u16 {
        let debug_port = self.allocate_debug_port();
        let env_vars = self.build_env_vars(session_id);
        let env_refs: Vec<(&str, &str)> = env_vars
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        if self.stack.is_realized() {
            // Use the `=` form: with `--remote-debugging-port <port>`, Chromium
            // parses the URL as a second target and exits via headless_shell.cc.
            // --bitmap treats each cell as a pixel instead of a 2x4 half-block quadrant,
            // dramatically improving rendering resolution.
            let zoom = self.config.borrow().browser_zoom;
            terminal.spawn_command(
                &["carbonyl",
                  &format!("--remote-debugging-port={debug_port}"),
                  "--bitmap",
                  &format!("--zoom={}", (zoom * 100.0).round() as u16),
                  url],
                None,
                &env_refs,
            );
        }

        debug_port
    }

    /// Stop URL polling and remove browser state for a pane.
    fn stop_url_poll(&self, pane_id: &str) {
        if let Some(state) = self.browser_panes.borrow_mut().remove(pane_id) {
            if let Some(flag) = &state.stop_poll {
                flag.store(true, Ordering::Relaxed);
            }
            if let Some(timer) = state.poll_timer {
                timer.remove();
            }
        }
    }

    /// Start periodic URL polling via CDP /json/list for a browser pane.
    /// HTTP requests run on a background thread to avoid blocking the GTK main loop.
    fn start_url_poll(&self, pane_id: &str, session_id: &str, debug_port: u16) {
        let pid = pane_id.to_string();
        let sid = session_id.to_string();
        let sidebar = self.sidebar.clone();
        let slot_titles = self.slot_title_labels.clone();
        let browser_panes = self.browser_panes.clone();
        let on_state_changed = self.on_state_changed.clone();

        let (tx, rx) = std::sync::mpsc::channel();
        let stop_flag = Arc::new(AtomicBool::new(false));

        // Background thread: polls CDP endpoint every 500ms, sends results to main thread.
        let flag = stop_flag.clone();
        std::thread::spawn(move || {
            let url = format!("http://127.0.0.1:{debug_port}/json/list");
            while !flag.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if flag.load(Ordering::Relaxed) {
                    break;
                }

                let result = minreq::get(&url).send().ok()
                    .map(|r| r.into_bytes())
                    .and_then(|body| {
                        let targets: Vec<serde_json::Value> = serde_json::from_slice(&body).ok()?;
                        let target = targets.iter().find(|t| {
                            t.get("type").and_then(|v| v.as_str()) == Some("page")
                        })?;

                        let url = target.get("url").and_then(|v| v.as_str())
                            .unwrap_or("").to_string();
                        let title = target.get("title").and_then(|v| v.as_str())
                            .filter(|t| !t.is_empty())
                            .map(|t| t.to_string());

                        Some(PollResult { url, title })
                    });

                if let Some(result) = result
                    && tx.send(result).is_err()
                {
                    break;
                }
            }
        });

        // Main thread: non-blocking poll for results from the background thread.
        let source_id = glib::timeout_add_local(
            std::time::Duration::from_millis(50),
            move || {
                let Ok(mut panes) = browser_panes.try_borrow_mut() else {
                    return glib::ControlFlow::Continue;
                };

                let Some(state) = panes.get_mut(&pid) else {
                    return glib::ControlFlow::Break;
                };

                let rx = match state.poll_rx.as_ref() {
                    Some(rx) => rx,
                    None => return glib::ControlFlow::Break,
                };

                let result = match rx.try_recv() {
                    Ok(r) => r,
                    Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return glib::ControlFlow::Break,
                };

                let url_changed = state.url != result.url && !result.url.is_empty();
                let title_changed = state.page_title != result.title;

                if url_changed {
                    state.url = result.url.clone();
                }
                if title_changed {
                    state.page_title = result.title.clone();
                }

                drop(panes);

                if url_changed || title_changed {
                    let display_title = result.title.as_deref().unwrap_or(&result.url);
                    sidebar.update_browser_display(&sid, display_title, &result.url);
                    if let Some(label) = slot_titles.borrow().get(&sid) {
                        label.set_text(display_title);
                    }

                    if let Some(ref callback) = on_state_changed {
                        callback();
                    }
                }

                glib::ControlFlow::Continue
            },
        );

        if let Some(state) = self.browser_panes.borrow_mut().get_mut(pane_id) {
            state.poll_timer = Some(source_id);
            state.poll_rx = Some(rx);
            state.stop_poll = Some(stop_flag);
        }
    }

    fn find_session(&self, session_id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == session_id)
    }

    fn find_session_mut(&mut self, session_id: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id == session_id)
    }

    /// Register a fully-built session + split view into the UI and internal collections.
    fn register_session(
        &mut self,
        mut session: Session,
        split_view: SplitView,
        active_hint: Option<&str>,
    ) -> String {
        let color_index = self.next_color_index.get() % crate::theme::TAB_COLOR_COUNT;
        self.next_color_index
            .set(self.next_color_index.get().wrapping_add(1));
        session.color_index = color_index;

        let id = session.id.clone();
        let widget = split_view.build_widget();

        self.stack.add_named(&widget, Some(&id));
        self.sidebar.add_tab(&session, active_hint);
        self.split_views.insert(id.clone(), split_view);
        self.sessions.push(session);
        self.switch_to(&id);
        self.notify_state_changed();

        id
    }

    pub fn create_session(&mut self, title: Option<&str>, cwd: Option<&str>) -> String {
        self.create_session_in_group(title, cwd, crate::session::DEFAULT_GROUP)
    }

    pub fn create_session_in_group(&mut self, title: Option<&str>, cwd: Option<&str>, group_id: &str) -> String {
        self.create_session_inner(title, cwd, group_id, SpawnAction::Shell)
    }

    pub fn create_session_with_command(&mut self, title: &str, cwd: Option<&str>, argv: &[&str]) -> String {
        let group_id = self.active_group_id()
            .unwrap_or(crate::session::DEFAULT_GROUP)
            .to_string();

        self.create_session_inner(Some(title), cwd, &group_id, SpawnAction::Command(argv))
    }

    pub fn create_session_with_command_in_group(
        &mut self, title: &str, cwd: Option<&str>, group_id: &str, argv: &[&str],
    ) -> String {
        self.create_session_inner(Some(title), cwd, group_id, SpawnAction::Command(argv))
    }

    fn create_session_inner(
        &mut self,
        title: Option<&str>,
        cwd: Option<&str>,
        group_id: &str,
        spawn: SpawnAction<'_>,
    ) -> String {
        let default_title = cwd
            .map(|c| folder_name(c).to_string())
            .unwrap_or_else(|| "New tab".to_string());

        let mut session = Session::new(title.unwrap_or(&default_title).to_string());
        session.group_id = group_id.to_string();
        session.cwd = cwd.map(|s| s.to_string());
        let id = session.id.clone();

        let env_vars = self.build_env_vars(&id);
        let env_refs: Vec<(&str, &str)> = env_vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();

        let pane_id = uuid::Uuid::new_v4().to_string();
        let terminal = VteTerminal::new_with_config(&self.config.borrow());

        if self.stack.is_realized() {
            match spawn {
                SpawnAction::Shell => terminal.spawn_shell(cwd, &env_refs),
                SpawnAction::Command(argv) => terminal.spawn_command(argv, cwd, &env_refs),
            }
        }

        self.wire_vte_signals(&terminal, &id, &pane_id);

        let active_hint = self.active_id.as_deref().map(|s| s.to_string());
        let split_view = SplitView::new(terminal, pane_id);

        self.register_session(session, split_view, active_hint.as_deref())
    }

    /// Create a new browser session running Carbonyl with the given URL.
    pub fn create_browser_session(&mut self, url: &str) -> Result<String, String> {
        if !carbonyl_available() {
            return Err(CARBONYL_NOT_FOUND.to_string());
        }

        let session = Session::new_browser(url.to_string());
        let id = session.id.clone();

        let pane_id = uuid::Uuid::new_v4().to_string();
        let terminal = VteTerminal::new_with_config(&self.config.borrow());

        let debug_port = self.spawn_carbonyl_for(&terminal, &id, url);

        self.wire_vte_signals(&terminal, &id, &pane_id);

        let active_hint = self.active_id.as_deref().map(|s| s.to_string());
        let split_view = SplitView::new(terminal, pane_id.clone());

        // Register browser pane state and start URL polling
        self.browser_panes.borrow_mut().insert(pane_id.clone(), BrowserPaneState::new(
            url.to_string(), None, debug_port,
        ));

        let session_id = self.register_session(session, split_view, active_hint.as_deref());

        // Set initial browser display (globe icon + URL as both title and subtitle)
        self.sidebar.update_browser_display(&session_id, url, url);

        // Start URL poll after register (needs session ID + sidebar refs)
        self.start_url_poll(&pane_id, &session_id, debug_port);

        Ok(session_id)
    }

    /// Wire VTE signals to update tab title, subtitle, git branch, and PR.
    fn wire_vte_signals(&self, terminal: &VteTerminal, session_id: &str, pane_id: &str) {
        // Shared state for git command detection across title + CWD handlers
        let last_was_git_cmd: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let pending_redetect: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));

        // Window title changes (shows running command name)
        let sidebar = self.sidebar.clone();
        let slot_titles = self.slot_title_labels.clone();
        let sid = session_id.to_string();
        let last_git_cmd = last_was_git_cmd.clone();
        let pending = pending_redetect.clone();

        terminal.on_title_changed(move |title, cwd_uri| {
            let Some(title) = title.filter(|t| !t.is_empty()) else { return };

            let was_git_command = last_git_cmd.replace(crate::git::is_git_command(&title));

            if is_shell_title(&title) {
                // Shell regained control — reset title to folder name
                if let Some(cwd) = cwd_uri.and_then(|uri| path_from_file_uri(&uri)) {
                    let folder = folder_name(&cwd);
                    sidebar.update_cwd(&sid, folder, &display_path(&cwd));
                    if let Some(label) = slot_titles.borrow().get(&sid) {
                        label.set_text(&sidebar.tab_title(&sid).unwrap_or_else(|| folder.to_string()));
                    }

                    // If the previous title was a git/gh command, re-detect branch + PR
                    if was_git_command {
                        if let Some(source_id) = pending.take() {
                            source_id.remove();
                        }

                        let sidebar = sidebar.clone();
                        let sid = sid.clone();
                        let pending_for_timeout = pending.clone();

                        let source_id = glib::timeout_add_local_once(
                            std::time::Duration::from_secs(2),
                            move || {
                                pending_for_timeout.set(None);
                                detect_branch_and_pr(&cwd, &sidebar, &sid);
                            },
                        );

                        pending.set(Some(source_id));
                    }
                }
            } else {
                sidebar.update_title(&sid, &title);
                if let Some(label) = slot_titles.borrow().get(&sid) {
                    label.set_text(&sidebar.tab_title(&sid).unwrap_or_else(|| title.clone()));
                }
            }
        });

        // CWD changes (updates folder name, subtitle path, git branch, and PR)
        let sidebar = self.sidebar.clone();
        let slot_titles_cwd = self.slot_title_labels.clone();
        let sid = session_id.to_string();
        let pid = pane_id.to_string();
        let last_cwd: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let cwds = self.session_cwds.clone();
        let browser_panes_for_cwd = self.browser_panes.clone();

        terminal.on_cwd_changed(move |cwd_uri| {
            // Skip CWD/branch updates for browser panes
            if browser_panes_for_cwd.borrow().contains_key(&pid) {
                return;
            }
            let path = cwd_uri.and_then(|uri| path_from_file_uri(&uri));

            let Some(cwd) = path else {
                sidebar.update_branch(&sid, None);
                sidebar.update_pr(&sid, None);
                return;
            };

            if last_cwd.borrow().as_deref() == Some(cwd.as_str()) {
                return;
            }
            *last_cwd.borrow_mut() = Some(cwd.clone());

            let Ok(mut cwds_ref) = cwds.try_borrow_mut() else { return };
            cwds_ref.insert(pid.clone(), cwd.clone());
            drop(cwds_ref);

            // Update tab title (folder name) and subtitle (full display path)
            let folder = folder_name(&cwd);
            sidebar.update_cwd(&sid, folder, &display_path(&cwd));
            if let Some(label) = slot_titles_cwd.borrow().get(&sid) {
                label.set_text(&sidebar.tab_title(&sid).unwrap_or_else(|| folder.to_string()));
            }

            // Cancel any pending git-command re-detection since CWD change supersedes it
            if let Some(source_id) = pending_redetect.take() {
                source_id.remove();
            }

            let sidebar = sidebar.clone();
            let sid = sid.clone();
            detect_branch_and_pr(&cwd, &sidebar, &sid);
        });
    }

    pub fn destroy_session(&mut self, session_id: &str) {
        // Capture group context before removing from sidebar
        let group_siblings = self.sidebar.group_id_for_session(session_id)
            .map(|gid| self.sidebar.ordered_session_ids_in_group(&gid));

        let was_visible = self.split_layout.contains_session(session_id);
        let was_split = self.split_layout.is_split();

        // Detach surviving sessions' widgets from the multi-split container before removal
        if was_visible && was_split {
            self.clear_split_page();
        }

        // Clean up pane CWDs and browser state before removing the split view
        if let Some(sv) = self.split_views.get(session_id) {
            let mut cwds = self.session_cwds.borrow_mut();

            for pane_id in sv.pane_ids() {
                cwds.remove(&pane_id);
            }

            drop(cwds);

            for pane_id in sv.pane_ids() {
                self.stop_url_poll(&pane_id);
            }
        }

        self.bell_timestamps.borrow_mut().remove(session_id);

        if let Some(child) = self.stack.child_by_name(session_id) {
            SplitView::clear_paned_children(&child);
            self.stack.remove(&child);
        }

        self.notification_store.borrow_mut().clear_session(session_id);

        self.sidebar.remove_tab(session_id);
        self.split_views.remove(session_id);
        self.sessions.retain(|s| s.id != session_id);

        self.notify_state_changed();

        if self.sessions.is_empty() {
            self.split_layout.remove_session(session_id, None);
            self.active_id = None;
            if let Some(ref on_empty) = self.on_empty {
                on_empty();
            }
        } else if was_visible {
            if was_split {
                self.split_layout.remove_session(session_id, None);
                self.sync_viewport(true);
            } else {
                let next_id = self.find_focus_after_close(session_id, group_siblings);
                self.split_layout.remove_session(session_id, next_id.as_deref());
                self.sync_viewport(true);
            }
        }
    }

    /// Find the best tab to focus after closing a session.
    /// Priority: previous in group → next in group → first visible tab → first non-visible tab.
    fn find_focus_after_close(
        &self,
        closed_id: &str,
        group_siblings_before_close: Option<Vec<String>>,
    ) -> Option<String> {
        if let Some(ids) = group_siblings_before_close
            && let Some(pos) = ids.iter().position(|id| id == closed_id) {
                if pos > 0 {
                    return Some(ids[pos - 1].clone());
                }

                if pos + 1 < ids.len() {
                    return Some(ids[pos + 1].clone());
                }
            }

        for gid in self.sidebar.ordered_visible_group_ids() {
            if let Some(id) = self.sidebar.first_session_id_in_group(&gid) {
                return Some(id);
            }
        }

        for gid in self.sidebar.ordered_group_ids() {
            if let Some(id) = self.sidebar.first_session_id_in_group(&gid) {
                return Some(id);
            }
        }

        None
    }

    pub fn close_others(&mut self, keep_id: &str) {
        let to_remove: Vec<String> = self.sessions.iter()
            .filter(|s| s.id != keep_id)
            .map(|s| s.id.clone())
            .collect();

        for id in to_remove {
            self.destroy_session(&id);
        }

        self.notify_state_changed();
    }

    pub fn update_session_status(&mut self, session_id: &str, status: SessionStatus) {
        if let Some(session) = self.find_session_mut(session_id) {
            session.status = status;
            self.sidebar.update_status(session_id, &status);
        }
    }

    pub fn set_agent_pid(&mut self, session_id: &str, pid: Option<u32>) {
        if let Some(session) = self.find_session_mut(session_id) {
            session.agent_pid = pid;
        }
    }

    pub fn set_agent_provider(&mut self, session_id: &str, provider: Option<String>) {
        if let Some(session) = self.find_session_mut(session_id) {
            session.agent_provider = provider;
            self.notify_state_changed();
        }
    }

    pub fn set_agent_session_id(&mut self, session_id: &str, agent_session_id: Option<String>) {
        if let Some(session) = self.find_session_mut(session_id) {
            session.agent_session_id = agent_session_id;
            self.notify_state_changed();
        }
    }

    pub fn set_agent_binary(&mut self, session_id: &str, binary: Option<String>) {
        if let Some(session) = self.find_session_mut(session_id) {
            session.agent_binary = binary;
            self.notify_state_changed();
        }
    }

    pub fn session_terminal(&self, session_id: &str) -> Option<Rc<VteTerminal>> {
        self.split_views.get(session_id).and_then(|sv| sv.focused_terminal())
    }

    pub fn take_pending_resumes(&mut self) -> Vec<(String, String, Option<String>, Option<String>)> {
        let sidebar = &self.sidebar;

        self.sessions.iter_mut()
            .filter(|s| !sidebar.is_group_collapsed(&s.group_id))
            .filter_map(|s| {
                s.pending_resume_id.take().map(|cid| {
                    (s.id.clone(), cid, s.pending_resume_binary.take(), s.pending_resume_provider.take())
                })
            })
            .collect()
    }

    pub fn take_pending_resumes_for_group(&mut self, group_id: &str) -> Vec<(String, String, Option<String>, Option<String>)> {
        self.sessions.iter_mut()
            .filter(|s| s.group_id == group_id)
            .filter_map(|s| {
                s.pending_resume_id.take().map(|cid| {
                    (s.id.clone(), cid, s.pending_resume_binary.take(), s.pending_resume_provider.take())
                })
            })
            .collect()
    }

    pub fn spawn_deferred(&self) {
        for session in &self.sessions {
            if !self.sidebar.is_group_collapsed(&session.group_id) {
                self.spawn_restored_panes(&session.id);
            }
        }
    }

    pub fn spawn_group_sessions(&self, group_id: &str) {
        for session in &self.sessions {
            if session.group_id == group_id {
                self.spawn_restored_panes(&session.id);
            }
        }
    }

    /// Detach all widgets from the multi-session split page without dropping live terminals.
    fn clear_split_page(&mut self) {
        if let Some(old_page) = self.stack.child_by_name(MULTI_SPLIT_PAGE) {
            self.stack.grab_focus();
            SplitView::clear_paned_children(&old_page);

            for (_sid, slot_box) in self.slot_containers.drain() {
                while let Some(child) = slot_box.first_child() {
                    SplitView::clear_paned_children(&child);
                    slot_box.remove(&child);
                }
            }

            self.stack.remove(&old_page);
        } else {
            self.slot_containers.clear();
        }

        self.slot_title_labels.borrow_mut().clear();
    }

    fn build_split_node_widget(
        &mut self,
        node: &ViewportNode,
        focused_slot: Option<&str>,
    ) -> Option<Widget> {
        match node {
            ViewportNode::Slot { slot_id, session_id } => {
                let body = self.split_views.get(session_id)?.build_widget();
                body.set_hexpand(true);
                body.set_vexpand(true);

                let color_index = self
                    .find_session(session_id)
                    .map(|s| s.color_index)
                    .unwrap_or(0);

                let slot_box = gtk4::Box::new(Orientation::Vertical, 0);
                slot_box.add_css_class("session-slot");
                slot_box.add_css_class(&crate::theme::tab_color_class(color_index));
                if focused_slot == Some(slot_id.as_str()) {
                    slot_box.add_css_class("session-slot--focused");
                }

                let header = gtk4::Box::new(Orientation::Horizontal, 6);
                header.add_css_class("session-slot-header");

                let title_text = self
                    .sidebar
                    .tab_title(session_id)
                    .or_else(|| self.find_session(session_id).map(|s| s.title.clone()))
                    .unwrap_or_default();

                let title_label = Label::new(Some(&title_text));
                title_label.add_css_class("session-slot-title");
                title_label.set_xalign(0.0);
                title_label.set_hexpand(true);
                title_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);

                // Clicking the header focuses this split session
                let mgr_focus = self.self_weak.clone();
                let sid_focus = session_id.clone();
                let header_click = GestureClick::new();
                header_click.set_button(1);
                header_click.connect_released(move |gesture, _, _, _| {
                    gesture.set_state(gtk4::EventSequenceState::Claimed);
                    if let Some(mgr) = mgr_focus.upgrade()
                        && let Ok(mut m) = mgr.try_borrow_mut()
                    {
                        m.focus_visible_session(&sid_focus, true);
                    }
                });
                header.add_controller(header_click);

                let close_btn = Button::with_label("\u{00d7}");
                close_btn.add_css_class("session-slot-close-btn");
                close_btn.set_tooltip_text(Some("Close split view (keeps session open)"));

                // Defer teardown to idle so the button's own click sequence finishes first
                let mgr_close = self.self_weak.clone();
                let slot_id_close = slot_id.clone();
                let close_click = GestureClick::new();
                close_click.set_button(1);
                close_click.connect_pressed(move |gesture, _, _, _| {
                    gesture.set_state(gtk4::EventSequenceState::Claimed);
                });
                close_click.connect_released(move |_, _, _, _| {
                    let mgr = mgr_close.clone();
                    let slot = slot_id_close.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(mgr) = mgr.upgrade()
                            && let Ok(mut m) = mgr.try_borrow_mut()
                        {
                            m.close_split_slot(&slot);
                        }
                    });
                });
                close_btn.add_controller(close_click);

                header.append(&title_label);
                header.append(&close_btn);

                slot_box.append(&header);
                slot_box.append(&body);

                self.slot_containers.insert(session_id.clone(), slot_box.clone());
                self.slot_title_labels
                    .borrow_mut()
                    .insert(session_id.clone(), title_label);

                Some(slot_box.upcast())
            }
            ViewportNode::Split { orientation, first, second } => {
                let first_w = self.build_split_node_widget(first, focused_slot)?;
                let second_w = self.build_split_node_widget(second, focused_slot)?;

                let gtk_orient = match orientation {
                    SplitOrientation::Horizontal => Orientation::Horizontal,
                    SplitOrientation::Vertical => Orientation::Vertical,
                };

                let paned = Paned::new(gtk_orient);
                paned.set_start_child(Some(&first_w));
                paned.set_end_child(Some(&second_w));
                paned.set_shrink_start_child(false);
                paned.set_shrink_end_child(false);
                paned.set_resize_start_child(true);
                paned.set_resize_end_child(true);
                Some(paned.upcast())
            }
        }
    }

    /// Reconcile the GTK Stack and sidebar indicators with `self.split_layout`.
    fn sync_viewport(&mut self, grab_focus: bool) {
        let visible_ids = self.split_layout.visible_session_ids();
        let focused_sid = self.split_layout.focused_session_id().map(String::from);
        self.active_id = focused_sid.clone();

        if self.split_layout.is_split() {
            for sid in &visible_ids {
                self.spawn_restored_panes(sid);
            }

            self.clear_split_page();

            for sid in &visible_ids {
                if let Some(old) = self.stack.child_by_name(sid) {
                    SplitView::clear_paned_children(&old);
                    self.stack.remove(&old);
                }
            }

            let root = self.split_layout.root().cloned();
            let focused_slot = self.split_layout.focused_slot_id().map(String::from);

            if let Some(root_node) = root
                && let Some(widget) = self.build_split_node_widget(&root_node, focused_slot.as_deref())
            {
                self.stack.add_named(&widget, Some(MULTI_SPLIT_PAGE));
                self.stack.set_visible_child_name(MULTI_SPLIT_PAGE);
            }

            self.sidebar.set_split_visible(&visible_ids);

            if let Some(ref sid) = focused_sid {
                self.sidebar.set_active(sid);
                self.notification_store.borrow_mut().mark_read(sid);

                if grab_focus
                    && let Some(sv) = self.split_views.get(sid)
                    && let Some(vt) = sv.focused_terminal()
                {
                    glib::idle_add_local_once(move || {
                        vt.grab_focus();
                    });
                }
            }
        } else {
            self.clear_split_page();
            self.sidebar.set_split_visible(&[]);

            if let Some(ref sid) = focused_sid {
                self.spawn_restored_panes(sid);

                if self.stack.child_by_name(sid).is_none()
                    && let Some(sv) = self.split_views.get(sid)
                {
                    sv.rebuild_in_stack(&self.stack, sid);
                }

                self.stack.set_visible_child_name(sid);
                self.sidebar.set_active(sid);
                self.notification_store.borrow_mut().mark_read(sid);

                if grab_focus
                    && let Some(sv) = self.split_views.get(sid)
                    && let Some(vt) = sv.focused_terminal()
                {
                    vt.grab_focus();
                }
            }
        }
    }

    /// Move focus to a session that is already visible in the multi-session split layout
    /// without tearing down or rebuilding GTK widgets.
    fn focus_visible_session(&mut self, session_id: &str, grab_focus: bool) {
        self.split_layout.focus_session(session_id);
        self.active_id = Some(session_id.to_string());

        for (sid, slot_box) in &self.slot_containers {
            if sid == session_id {
                slot_box.add_css_class("session-slot--focused");
            } else {
                slot_box.remove_css_class("session-slot--focused");
            }
        }

        self.sidebar.set_active(session_id);
        self.notification_store.borrow_mut().mark_read(session_id);

        if grab_focus
            && let Some(sv) = self.split_views.get(session_id)
            && let Some(vt) = sv.focused_terminal()
        {
            vt.grab_focus();
        }
    }

    /// Rebuild a single session's GTK widgets — either inside the multi-session split
    /// viewport (when visible in split mode) or directly in `self.stack`.
    fn rebuild_session_view(&mut self, session_id: &str) {
        if self.split_layout.is_split() && self.split_layout.contains_session(session_id) {
            self.sync_viewport(true);
        } else if let Some(sv) = self.split_views.get(session_id) {
            sv.rebuild_in_stack(&self.stack, session_id);
        }
    }

    pub fn switch_to(&mut self, session_id: &str) {
        self.spawn_restored_panes(session_id);

        match self.split_layout.select_session(session_id) {
            SelectOutcome::FocusedExisting if self.split_layout.is_split() => {
                self.focus_visible_session(session_id, true);
            }
            _ => {
                self.sync_viewport(true);
            }
        }

        self.notify_state_changed();
    }

    /// Open `session_id` alongside the currently focused session in split screen.
    pub fn open_in_split(&mut self, session_id: &str, orientation: SplitOrientation) {
        if self.find_session(session_id).is_none() {
            return;
        }

        self.spawn_restored_panes(session_id);

        match self.split_layout.split_with_session(session_id, orientation) {
            SplitOutcome::FocusedExisting => {
                self.focus_visible_session(session_id, true);
            }
            SplitOutcome::Rebuilt => {
                self.sync_viewport(true);
            }
        }

        self.notify_state_changed();
    }

    /// Close a split slot by ID without terminating its underlying session.
    pub fn close_split_slot(&mut self, slot_id: &str) {
        if self.split_layout.close_slot(slot_id).is_some() {
            self.sync_viewport(true);
            self.notify_state_changed();
        }
    }

    /// Close the currently focused split slot without terminating its underlying session.
    pub fn close_focused_split_slot(&mut self) {
        if self.split_layout.close_focused_slot().is_some() {
            self.sync_viewport(true);
            self.notify_state_changed();
        }
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active_id.as_deref()
    }

    pub fn active_group_id(&self) -> Option<&str> {
        self.active_id.as_deref().and_then(|id| self.session_group_id(id))
    }

    pub fn active_terminal_vte(&self) -> Option<Rc<VteTerminal>> {
        self.active_id.as_deref()
            .and_then(|id| self.split_views.get(id))
            .and_then(|sv| sv.focused_terminal())
    }

    /// Navigate between split panes in the active session, crossing over into
    /// adjacent split sessions when reaching the edge of internal panes.
    pub fn navigate_pane(&mut self, direction: Direction) {
        let Some(active_id) = self.active_id.clone() else { return };

        if let Some(sv) = self.split_views.get(&active_id)
            && let Some(term) = sv.navigate(direction)
        {
            term.grab_focus();
            return;
        }

        if self.split_layout.is_split()
            && let Some(target_sid) = self.split_layout.navigate(direction)
        {
            self.focus_visible_session(&target_sid, true);
        }
    }

    /// Update the focused pane for a session (called by focus tracking).
    fn update_focused_pane(&self, session_id: &str, pane_id: &str) {
        if let Some(sv) = self.split_views.get(session_id) {
            sv.set_focused_pane_id(pane_id);
        }
    }

    /// Split the focused pane in the active session.
    /// Static method — needs Rc<RefCell<Self>> to wire child-exited on the new pane.
    pub fn split_active_pane(self_ref: &Rc<RefCell<Self>>, orientation: gtk4::Orientation) -> bool {
        let mgr = self_ref.borrow();
        let Some(active_id) = mgr.active_id.clone() else { return false };
        let Some(sv) = mgr.split_views.get(&active_id) else { return false };

        // Get the focused terminal's CWD before splitting (split changes focus)
        let cwd = sv.focused_terminal()
            .and_then(|t| t.current_directory_uri())
            .and_then(|uri| path_from_file_uri(&uri));

        let config = mgr.config.borrow();
        let (new_pane_id, new_vt) = sv.split(orientation, &config);
        drop(config);

        let env_vars = mgr.build_env_vars(&active_id);
        let env_refs: Vec<(&str, &str)> = env_vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        sv.spawn_pane(&new_pane_id, cwd.as_deref(), &env_refs);

        // Wire title/CWD signals on the new terminal
        mgr.wire_vte_signals(&new_vt, &active_id, &new_pane_id);

        // Focus the new pane
        let vt = new_vt.clone();
        glib::idle_add_local_once(move || { vt.grab_focus(); });

        drop(mgr);

        // Rebuild widget tree (either inside multi-session split or in stack)
        self_ref.borrow_mut().rebuild_session_view(&active_id);

        // Wire child-exited, focus tracking, and bell (needs Rc<RefCell<Self>>)
        Self::wire_pane_child_exited(self_ref, &active_id, &new_pane_id, &new_vt);
        Self::wire_pane_focus(self_ref, &active_id, &new_pane_id, &new_vt);
        Self::wire_pane_bell(self_ref, &active_id, &new_vt);
        Self::wire_pane_status(self_ref, &active_id, &new_vt);

        self_ref.borrow().notify_state_changed();

        true
    }

    /// Split the focused pane in the active session with a new browser pane running Carbonyl.
    /// Static method — needs Rc<RefCell<Self>> to wire child-exited on the new pane (DES-002).
    pub fn split_with_browser(self_ref: &Rc<RefCell<Self>>, url: &str) -> Result<(), String> {
        if !carbonyl_available() {
            return Err(CARBONYL_NOT_FOUND.to_string());
        }

        let (active_id, new_pane_id, new_vt, debug_port) = {
            let mgr = self_ref.borrow();
            let Some(active_id) = mgr.active_id.clone() else { return Ok(()) };
            let Some(sv) = mgr.split_views.get(&active_id) else { return Ok(()) };

            let config = mgr.config.borrow();
            let (new_pane_id, new_vt) = sv.split(gtk4::Orientation::Horizontal, &config);
            drop(config);

            let debug_port = mgr.spawn_carbonyl_for(&new_vt, &active_id, url);

            // Wire title/CWD signals on the new terminal
            mgr.wire_vte_signals(&new_vt, &active_id, &new_pane_id);

            (active_id, new_pane_id, new_vt.clone(), debug_port)
        };

        // Rebuild widget tree (either inside multi-session split or in stack)
        self_ref.borrow_mut().rebuild_session_view(&active_id);

        // Focus the new pane
        let vt = new_vt.clone();
        glib::idle_add_local_once(move || { vt.grab_focus(); });

        // Wire child-exited, focus tracking, bell, status via static methods
        Self::wire_pane_child_exited(self_ref, &active_id, &new_pane_id, &new_vt);
        Self::wire_pane_focus(self_ref, &active_id, &new_pane_id, &new_vt);
        Self::wire_pane_bell(self_ref, &active_id, &new_vt);
        Self::wire_pane_status(self_ref, &active_id, &new_vt);

        // Register browser pane state and start URL polling
        {
            let mgr = self_ref.borrow();
            mgr.browser_panes.borrow_mut().insert(new_pane_id.clone(), BrowserPaneState::new(
                url.to_string(), None, debug_port,
            ));

            mgr.sidebar.update_browser_display(&active_id, url, url);
            mgr.start_url_poll(&new_pane_id, &active_id, debug_port);
            mgr.notify_state_changed();
        }

        Ok(())
    }

    /// Close the focused pane in the active session. Returns true if the session should be destroyed.
    pub fn close_active_pane(&mut self) -> bool {
        let Some(active_id) = self.active_id.clone() else { return false };
        let Some(sv) = self.split_views.get(&active_id) else { return false };

        if sv.close_focused_pane() {
            return true; // Last pane — caller should destroy the session
        }

        // Rebuild widget tree (either inside multi-session split or in stack)
        self.rebuild_session_view(&active_id);

        // Focus the remaining terminal
        if let Some(sv) = self.split_views.get(&active_id)
            && let Some(vt) = sv.focused_terminal()
        {
            glib::idle_add_local_once(move || { vt.grab_focus(); });
        }

        false
    }

    pub fn switch_to_index(&mut self, index: usize) {
        let ordered = self.sidebar.ordered_session_ids();

        if let Some(id) = ordered.get(index).cloned() {
            self.switch_to(&id);
        }
    }

    pub fn switch_to_visible_index(&mut self, index: usize) {
        let ordered = self.sidebar.ordered_visible_session_ids();

        if let Some(id) = ordered.get(index).cloned() {
            self.switch_to(&id);
        }
    }

    pub fn switch_adjacent(&mut self, forward: bool) {
        let Some(active_id) = &self.active_id else { return };
        let ordered = self.sidebar.ordered_visible_session_ids();
        let Some(pos) = ordered.iter().position(|id| id == active_id) else { return };

        let target = circular_offset(pos, ordered.len(), forward);
        let id = ordered[target].clone();
        self.switch_to(&id);
    }

    pub fn switch_adjacent_group(&mut self, forward: bool) {
        let Some(active_id) = &self.active_id else { return };
        let Some(current_group) = self.sidebar.group_id_for_session(active_id) else { return };

        let group_order = self.sidebar.ordered_visible_group_ids();
        let Some(gpos) = group_order.iter().position(|g| g == &current_group) else { return };

        for offset in 1..group_order.len() {
            let target = circular_offset_by(gpos, group_order.len(), offset, forward);

            if let Some(id) = self.sidebar.first_session_id_in_group(&group_order[target]) {
                self.switch_to(&id);
                return;
            }
        }
    }

    pub fn switch_adjacent_with_notifications(&mut self, notif_store: &NotificationStore, forward: bool) -> bool {
        let Some(active_id) = &self.active_id else { return false };
        let ordered = self.sidebar.ordered_session_ids();

        let Some(id) = find_adjacent_matching(&ordered, active_id, forward, |id| {
            notif_store.unread_count(id) > 0
        }) else { return false };

        self.switch_to(&id);
        true
    }

    pub fn switch_adjacent_running(&mut self, forward: bool) -> bool {
        let Some(active_id) = &self.active_id else { return false };
        let ordered = self.sidebar.ordered_session_ids();

        let Some(id) = find_adjacent_matching(&ordered, active_id, forward, |id| {
            let has_active_status = self.find_session(id)
                .is_some_and(|s| !matches!(s.status, SessionStatus::Idle | SessionStatus::Exited));

            has_active_status
                || self.split_views.get(id).is_some_and(|sv| sv.has_running_command())
        }) else { return false };

        self.switch_to(&id);
        true
    }

    pub(crate) fn session_group_id(&self, session_id: &str) -> Option<&str> {
        self.sessions.iter().find(|s| s.id == session_id).map(|s| s.group_id.as_str())
    }

    pub(crate) fn move_session_to_group(&mut self, session_id: &str, new_group_id: &str) {
        let Some(session) = self.find_session_mut(session_id) else { return };

        if session.group_id == new_group_id { return; }

        session.group_id = new_group_id.to_string();
        self.sidebar.move_tab_to_group(session_id, new_group_id);
        self.notify_state_changed();
    }

    pub fn move_session_to_position(&mut self, session_id: &str, new_group_id: &str, _position: i32) {
        self.move_session_to_group(session_id, new_group_id);
    }

    pub fn sessions_with_agent_pid(&self) -> Vec<(String, u32, String)> {
        self.sessions.iter()
            .filter_map(|s| {
                if let (Some(pid), Some(provider)) = (s.agent_pid, &s.agent_provider) {
                    Some((s.id.clone(), pid, provider.clone()))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Trigger branch and PR re-detection for a session by looking up its current CWD.
    pub fn redetect_branch_and_pr(&self, session_id: &str) {
        let Some(sv) = self.split_views.get(session_id) else { return };
        let cwds = self.session_cwds.borrow();

        let cwd = sv.any_pane_id()
            .and_then(|pane_id| cwds.get(&pane_id).cloned());

        drop(cwds);

        let Some(cwd) = cwd else { return };
        detect_branch_and_pr(&cwd, &self.sidebar, session_id);
    }

    /// Close a specific pane in a specific session (used by child-exited handler).
    fn close_pane(&mut self, session_id: &str, pane_id: &str) {
        let should_destroy = {
            let Some(sv) = self.split_views.get(session_id) else { return };
            if !sv.has_pane(pane_id) { return; }

            sv.set_focused_pane_id(pane_id);
            sv.close_focused_pane()
        };

        let browser_crash_msg = self.browser_panes.borrow().get(pane_id)
            .filter(|state| state.created_at.elapsed().as_secs() < 2)
            .map(|state| format!(
                "Carbonyl exited unexpectedly.\nURL: {}\nDebug port: {}",
                state.url, state.debug_port
            ));

        self.session_cwds.borrow_mut().remove(pane_id);
        self.stop_url_poll(pane_id);

        if should_destroy {
            self.destroy_session(session_id);
        }

        if let Some(msg) = browser_crash_msg {
            if let Some(ref callback) = self.on_browser_error {
                callback(msg);
            }
            return;
        }

        if should_destroy {
            return;
        }

        self.notify_state_changed();

        // Rebuild widget tree (either inside multi-session split or in stack)
        self.rebuild_session_view(session_id);

        // Only grab focus if this is the active session
        if self.active_id.as_deref() == Some(session_id)
            && let Some(sv) = self.split_views.get(session_id)
                && let Some(vt) = sv.focused_terminal() {
                    glib::idle_add_local_once(move || { vt.grab_focus(); });
                }
    }

    /// Wire child-exited on a single terminal pane.
    fn wire_pane_child_exited(
        self_ref: &Rc<RefCell<Self>>,
        session_id: &str,
        pane_id: &str,
        terminal: &VteTerminal,
    ) {
        let mgr = self_ref.clone();
        let sid = session_id.to_string();
        let pid = pane_id.to_string();

        terminal.on_child_exited(move |_status| {
            let mgr = mgr.clone();
            let sid = sid.clone();
            let pid = pid.clone();

            glib::idle_add_local_once(move || {
                mgr.borrow_mut().close_pane(&sid, &pid);
            });
        });
    }

    /// Wire all signal handlers (child-exited, focus tracking, bell) on ALL terminals
    /// in a session's split tree.
    pub fn wire_pane_signals(self_ref: &Rc<RefCell<Self>>, session_id: &str) {
        let terminals = {
            let borrow = self_ref.borrow();
            let Some(sv) = borrow.split_views.get(session_id) else { return };
            sv.collect_terminals()
        };

        for (pane_id, terminal) in &terminals {
            Self::wire_pane_child_exited(self_ref, session_id, pane_id, terminal);
            Self::wire_pane_focus(self_ref, session_id, pane_id, terminal);
            Self::wire_pane_bell(self_ref, session_id, terminal);
            Self::wire_pane_status(self_ref, session_id, terminal);
        }
    }

    /// Wire focus tracking on a single terminal pane.
    fn wire_pane_focus(
        self_ref: &Rc<RefCell<Self>>,
        session_id: &str,
        pane_id: &str,
        terminal: &VteTerminal,
    ) {
        let mgr = Rc::downgrade(self_ref);
        let sid = session_id.to_string();
        let pid = pane_id.to_string();

        let focus_controller = gtk4::EventControllerFocus::new();
        focus_controller.connect_enter(move |_| {
            let Some(mgr) = mgr.upgrade() else { return };

            let needs_session_focus = if let Ok(m) = mgr.try_borrow() {
                m.update_focused_pane(&sid, &pid);

                // Update sidebar display based on focused pane type
                let browser_panes = m.browser_panes.borrow();
                if let Some(state) = browser_panes.get(&pid) {
                    let display_title = state.page_title.as_deref().unwrap_or(&state.url);
                    m.sidebar.update_browser_display(&sid, display_title, &state.url);
                } else {
                    drop(browser_panes);

                    let cwds = m.session_cwds.borrow();
                    if let Some(cwd) = cwds.get(&pid) {
                        let folder = folder_name(cwd).to_string();
                        let display = display_path(cwd);
                        let cwd_owned = cwd.clone();
                        drop(cwds);

                        m.sidebar.update_cwd(&sid, &folder, &display);
                        detect_branch_and_pr(&cwd_owned, &m.sidebar, &sid);
                    }
                }

                m.split_layout.is_split() && m.active_id.as_deref() != Some(sid.as_str())
            } else {
                false
            };

            if needs_session_focus && let Ok(mut m) = mgr.try_borrow_mut() {
                m.focus_visible_session(&sid, false);
            }
        });

        terminal.as_widget().add_controller(focus_controller);
    }

    /// Wire bell notification on a single terminal pane.
    fn wire_pane_bell(
        self_ref: &Rc<RefCell<Self>>,
        session_id: &str,
        terminal: &VteTerminal,
    ) {
        let mgr = Rc::downgrade(self_ref);
        let sid = session_id.to_string();

        terminal.on_bell(move || {
            let Some(mgr) = mgr.upgrade() else { return };
            let Ok(m) = mgr.try_borrow() else { return };

            if m.active_id.as_deref() == Some(sid.as_str()) {
                return;
            }

            // Debounce: max 1 bell notification per 2 seconds per session
            let now = glib::DateTime::now_local()
                .map(|dt| dt.to_unix())
                .unwrap_or(0);

            let mut timestamps = m.bell_timestamps.borrow_mut();

            if let Some(&last) = timestamps.get(&sid)
                && now - last < 2 {
                    return;
                }

            timestamps.insert(sid.clone(), now);
            drop(timestamps);

            let notification = Notification::new(&sid, "Terminal bell received");
            m.notification_store.borrow_mut().add_notification(notification);
        });
    }

    /// Wire command-running status pill + completion notification on a single terminal pane.
    ///
    /// For non-Claude sessions, the badge is delayed by 3 seconds so that short-lived
    /// commands (cd, ls, …) never flash the Running pill.
    fn wire_pane_status(
        self_ref: &Rc<RefCell<Self>>,
        session_id: &str,
        terminal: &VteTerminal,
    ) {
        const RUNNING_BADGE_DELAY: std::time::Duration = std::time::Duration::from_secs(3);

        let mgr = Rc::downgrade(self_ref);
        let sid = session_id.to_string();
        let running = terminal.is_running().clone();
        let badge_visible = Rc::new(Cell::new(false));
        let pending_badge: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
        let last_command: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

        // Clone aliases at setup time to avoid borrowing config inside the closure
        let claude_aliases = self_ref.borrow().config.borrow().claude_aliases.clone();

        terminal.on_title_changed(move |title, _cwd_uri| {
            let Some(mgr) = mgr.upgrade() else { return };
            let Ok(m) = mgr.try_borrow() else { return };

            // Skip if agent hooks are controlling the status for this session
            let has_agent = m.find_session(&sid)
                .is_some_and(|s| s.agent_pid.is_some());

            if has_agent {
                return;
            }

            let Some(title) = title.filter(|t| !t.is_empty()) else { return };

            // Check if the title's first word matches a configured Claude alias or "pi".
            // Mark as running so subsequent title changes from agent's TUI
            // don't trigger a new command start.
            let title_lower = title.to_ascii_lowercase();
            let first_word = title_lower.split_whitespace().next().unwrap_or(&title_lower);

            let is_claude = claude_aliases.iter().any(|a| a.to_ascii_lowercase() == first_word);
            let is_pi = first_word == "pi";

            if is_claude || is_pi {
                running.set(true);

                // Save the matched alias for resume command injection
                let matched = first_word.to_string();
                let provider = if is_claude { "claude" } else { "pi" };
                drop(m);
                if let Ok(mut mgr_mut) = mgr.try_borrow_mut() {
                    mgr_mut.set_agent_binary(&sid, Some(matched));
                    if let Some(session) = mgr_mut.find_session_mut(&sid) {
                        session.agent_provider = Some(provider.to_string());
                    }
                }

                return;
            }

            if is_shell_title(&title) {
                if !running.replace(false) {
                    return;
                }

                // Cancel pending badge timeout — command finished before delay elapsed
                if let Some(source_id) = pending_badge.take() {
                    source_id.remove();
                }

                if badge_visible.replace(false) {
                    // Badge was visible — hide the Running pill
                    m.sidebar.update_status(&sid, &SessionStatus::Idle);

                    // Notify if tab is in background
                    if m.active_id.as_deref() != Some(sid.as_str()) {
                        if let Some(cmd) = last_command.borrow_mut().take() {
                            let notification = Notification::new(&sid, &format!("$ {cmd}"));
                            m.notification_store.borrow_mut().add_notification(notification);
                        }
                    } else {
                        last_command.borrow_mut().take();
                    }
                } else {
                    // Command finished before badge was shown — short-lived, just clean up
                    last_command.borrow_mut().take();
                }
            } else {
                // Track the command name (even if already running — command may have changed)
                *last_command.borrow_mut() = Some(title.to_string());

                if !running.replace(true) {
                    // New command — schedule delayed badge display

                    let mgr_weak = Rc::downgrade(&mgr);
                    let sid_timeout = sid.clone();
                    let badge_visible_timeout = badge_visible.clone();
                    let pending_badge_timeout = pending_badge.clone();

                    let source_id = glib::timeout_add_local_once(
                        RUNNING_BADGE_DELAY,
                        move || {
                            pending_badge_timeout.set(None);

                            let Some(mgr) = mgr_weak.upgrade() else { return };
                            let Ok(m) = mgr.try_borrow() else { return };

                            // Agent hooks may have taken over during the delay
                            let has_agent = m.find_session(&sid_timeout)
                                .is_some_and(|s| s.agent_pid.is_some());

                            if has_agent {
                                return;
                            }

                            badge_visible_timeout.set(true);
                            m.sidebar.update_status(&sid_timeout, &SessionStatus::Running);
                        },
                    );

                    pending_badge.set(Some(source_id));
                }
            }
        });
    }

    /// Save current session state for restoration on next launch.
    pub fn save_state(&self) {
        let groups = self.sidebar.group_ids().iter().map(|(id, name, collapsed)| {
            crate::config::SavedGroup { id: id.clone(), name: name.clone(), collapsed: *collapsed }
        }).collect();

        let cwds = self.session_cwds.borrow();
        let browser_panes = self.browser_panes.borrow();
        let ordered_ids = self.sidebar.ordered_session_ids();

        let active_session_index = self.active_id.as_ref()
            .and_then(|id| ordered_ids.iter().position(|sid| sid == id));

        let sessions_map: std::collections::HashMap<&str, &Session> = self.sessions.iter()
            .map(|s| (s.id.as_str(), s))
            .collect();

        let state = SessionState {
            sessions: ordered_ids.iter().filter_map(|id| {
                let s = sessions_map.get(id.as_str())?;

                let split_tree = self.split_views.get(&s.id)
                    .map(|sv| sv.to_saved(&cwds, &browser_panes))
                    .unwrap_or_else(|| crate::config::SavedSplitNode::Leaf {
                        cwd: cwds.get(&s.id).cloned().or_else(|| s.cwd.clone()),
                        url: None,
                        page_title: None,
                    });

                Some(SavedSession {
                    title: s.title.clone(),
                    split_tree,
                    group_id: s.group_id.clone(),
                    session_type: Some(s.session_type),
                    agent_provider: s.agent_provider.clone(),
                    agent_session_id: s.agent_session_id.clone(),
                    agent_binary: s.agent_binary.clone(),
                })
            }).collect(),
            groups,
            active_session_index,
        };

        state.save();
    }

    /// Restore a session from a saved split tree.
    #[allow(clippy::too_many_arguments)]
    pub fn restore_session_with_splits(
        &mut self,
        title: &str,
        group_id: &str,
        split_tree: &crate::config::SavedSplitNode,
        session_type: Option<crate::session::SessionType>,
        agent_session_id: Option<&str>,
        agent_binary: Option<&str>,
        agent_provider: Option<&str>,
    ) -> String {
        let mut session = crate::session::Session::new(title.to_string());
        session.group_id = group_id.to_string();
        if let Some(st) = session_type {
            session.session_type = st;
        }
        session.pending_resume_id = agent_session_id.map(|s| s.to_string());
        session.agent_binary = agent_binary.map(|s| s.to_string());
        session.pending_resume_binary = session.agent_binary.clone();
        session.pending_resume_provider = agent_provider.map(|s| s.to_string());
        session.agent_provider = agent_provider.map(|s| s.to_string());
        session.agent_session_id = agent_session_id.map(|s| s.to_string());
        let id = session.id.clone();

        let config = self.config.borrow();
        let (split_view, panes) = SplitView::from_saved(split_tree, &config);
        drop(config);

        // Wire signals for all panes
        for (pane_id, terminal) in split_view.collect_terminals() {
            self.wire_vte_signals(&terminal, &id, &pane_id);
        }

        // Store pane CWDs before register_session — which calls switch_to → spawn_restored_panes,
        // and must find the CWDs already in place or shells spawn in the default directory.
        // Also track browser panes for deferred spawn.
        let mut browser_pane_list: Vec<(String, String, Option<String>)> = Vec::new();
        {
            let mut cwds = self.session_cwds.borrow_mut();

            for (pane_id, cwd, url, page_title) in &panes {
                if let Some(c) = cwd {
                    cwds.insert(pane_id.clone(), c.clone());
                }
                if let Some(u) = url {
                    browser_pane_list.push((pane_id.clone(), u.clone(), page_title.clone()));
                }
            }
        }

        // Pre-register browser pane placeholders so spawn_restored_panes (called by
        // register_session → switch_to) skips them instead of spawning shells.
        if !browser_pane_list.is_empty() {
            let mut browser_panes = self.browser_panes.borrow_mut();
            for (pane_id, url, page_title) in &browser_pane_list {
                browser_panes.insert(pane_id.clone(), BrowserPaneState::new(
                    url.clone(), page_title.clone(), 0,
                ));
            }
        }

        self.register_session(session, split_view, None);

        // Spawn browser panes (shells are spawned by spawn_restored_panes)
        if !browser_pane_list.is_empty() && carbonyl_available() {
            for (pane_id, url, page_title) in browser_pane_list {
                self.spawn_restored_browser_pane(&id, &pane_id, &url, page_title.as_deref());
            }
        } else if !browser_pane_list.is_empty() {
            eprintln!("Skipping {} browser pane(s) — Carbonyl not found", browser_pane_list.len());
        }

        id
    }

    /// Spawn deferred shells for a restored session with per-pane CWDs.
    /// Skips panes that already have browser state (those are spawned separately).
    pub fn spawn_restored_panes(&self, session_id: &str) {
        let Some(sv) = self.split_views.get(session_id) else { return };

        if !sv.needs_spawn() { return; }

        let env_vars = self.build_env_vars(session_id);
        let env_refs: Vec<(&str, &str)> = env_vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let cwds = self.session_cwds.borrow();
        let browser_panes = self.browser_panes.borrow();

        for pane_id in sv.pane_ids() {
            // Skip browser panes — they're spawned via spawn_restored_browser_pane
            if browser_panes.contains_key(&pane_id) {
                continue;
            }
            let cwd = cwds.get(&pane_id).map(|s| s.as_str());
            sv.spawn_pane(&pane_id, cwd, &env_refs);
        }
    }

    /// Spawn Carbonyl in a restored browser pane, wire signals, and start URL polling.
    fn spawn_restored_browser_pane(
        &self,
        session_id: &str,
        pane_id: &str,
        url: &str,
        page_title: Option<&str>,
    ) {
        let Some(sv) = self.split_views.get(session_id) else { return };

        let Some(terminal) = sv.terminal_for_pane(pane_id) else {
            return;
        };

        let debug_port = self.spawn_carbonyl_for(&terminal, session_id, url);

        // Register browser pane state and start URL polling
        self.browser_panes.borrow_mut().insert(pane_id.to_string(), BrowserPaneState::new(
            url.to_string(), page_title.map(|s| s.to_string()), debug_port,
        ));

        let display_title = page_title.unwrap_or(url);
        self.sidebar.update_browser_display(session_id, display_title, url);

        self.start_url_poll(pane_id, session_id, debug_port);
    }

    fn build_env_vars(&self, session_id: &str) -> Vec<(String, String)> {
        let mut vars = vec![
            ("SEEMUX_SOCKET".to_string(), self.socket_path.to_string_lossy().to_string()),
            ("SEEMUX_SESSION_ID".to_string(), session_id.to_string()),
        ];

        if self.config.borrow().agent_teams_shim {
            // Derive paths from the socket_path rather than recomputing XDG_RUNTIME_DIR
            let seemux_dir = self.socket_path.parent().unwrap_or(std::path::Path::new("/"));
            let bin_dir = seemux_dir.join("bin");
            let existing_path = std::env::var("PATH").unwrap_or_default();

            vars.push(("PATH".to_string(), format!("{}:{existing_path}", bin_dir.display())));
        }

        vars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_shell_title_detects_user_at_host_path() {
        assert!(is_shell_title("agus@archlinux:/home/agus/projects"));
        assert!(is_shell_title("root@server:~/workspace"));
        assert!(is_shell_title("user@host:/"));
    }

    #[test]
    fn is_shell_title_ignores_command_names() {
        assert!(!is_shell_title("vim"));
        assert!(!is_shell_title("htop"));
        assert!(!is_shell_title("cargo build"));
        assert!(!is_shell_title(""));
    }

    #[test]
    fn is_shell_title_ignores_titles_without_path() {
        assert!(!is_shell_title("user@host:"));
        assert!(!is_shell_title("user@host:something"));
    }

    #[test]
    fn folder_name_extracts_last_component() {
        assert_eq!(folder_name("/home/user/projects"), "projects");
        assert_eq!(folder_name("/"), "/");
        assert_eq!(folder_name("single"), "single");
    }

    #[test]
    fn normalize_url_prepends_https() {
        assert_eq!(normalize_url("example.com"), Some("https://example.com".to_string()));
        assert_eq!(normalize_url("https://x.com"), Some("https://x.com".to_string()));
        assert_eq!(normalize_url("http://test.org"), Some("http://test.org".to_string()));
    }

    #[test]
    fn normalize_url_returns_none_for_empty() {
        assert_eq!(normalize_url(""), None);
        assert_eq!(normalize_url("  "), None);
        assert_eq!(normalize_url("\t\n"), None);
    }

    #[test]
    fn normalize_url_trims_whitespace() {
        assert_eq!(normalize_url("  example.com  "), Some("https://example.com".to_string()));
    }
}
