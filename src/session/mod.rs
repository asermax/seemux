pub mod agent_detect;
pub mod manager;

use serde::{Deserialize, Serialize};

pub const DEFAULT_GROUP: &str = "default";

/// Information needed to inject an agent resume command into a restored terminal tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingResume {
    pub session_id: String,
    pub agent_session_id: Option<String>,
    pub agent_binary: Option<String>,
    pub agent_provider: Option<String>,
    pub agent_args: Vec<String>,
    pub continue_last: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SessionType {
    #[default]
    Shell,
    Browser,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub status: SessionStatus,
    #[serde(default)]
    pub session_type: SessionType,
    pub agent_provider: Option<String>,
    pub agent_pid: Option<u32>,
    pub agent_session_id: Option<String>,
    /// The agent binary name detected from terminal title (e.g., "claude-dev" or "pi").
    #[serde(skip)]
    pub agent_binary: Option<String>,
    /// Extra CLI flags passed to the agent (e.g., `--dangerously-skip-permissions`).
    #[serde(default)]
    pub agent_args: Vec<String>,
    /// Whether an agent without an explicit session ID (e.g., OpenCode) should resume via `--continue`.
    #[serde(default)]
    pub agent_continue: bool,
    /// Set only during session restoration; consumed once to inject `<binary> --resume` or `<binary> --session`.
    /// Unlike `agent_session_id` (updated by hook events), this is never touched at runtime.
    #[serde(skip)]
    pub pending_resume_id: Option<String>,
    /// The binary name to use for resume, set during restoration alongside `pending_resume_id`.
    #[serde(skip)]
    pub pending_resume_binary: Option<String>,
    /// The provider name to use for resume, set during restoration alongside `pending_resume_id`.
    #[serde(skip)]
    pub pending_resume_provider: Option<String>,
    /// Extra CLI flags to include when resuming, set during restoration.
    #[serde(skip)]
    pub pending_resume_args: Vec<String>,
    /// Whether to resume with `--continue` when `pending_resume_id` is `None`.
    #[serde(skip)]
    pub pending_resume_continue: bool,
    pub created_at: i64,
    pub cwd: Option<String>,
    pub group_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SessionStatus {
    Idle,
    Running,
    NeedsInput,
    Completed,
    Error,
    Exited,
}

impl SessionStatus {
    pub fn label(&self) -> &str {
        match self {
            Self::Idle => "Idle",
            Self::Running => "Running",
            Self::NeedsInput => "Needs input",
            Self::Completed => "Completed",
            Self::Error => "Error",
            Self::Exited => "Exited",
        }
    }

    pub fn css_class(&self) -> &str {
        match self {
            Self::Idle => "status-pill--idle",
            Self::Running => "status-pill--running",
            Self::NeedsInput => "status-pill--needs-input",
            Self::Completed => "status-pill--completed",
            Self::Error => "status-pill--error",
            Self::Exited => "status-pill--idle",
        }
    }
}

impl Session {
    pub fn new(title: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            status: SessionStatus::Idle,
            session_type: SessionType::Shell,
            agent_provider: None,
            agent_pid: None,
            agent_session_id: None,
            agent_binary: None,
            agent_args: Vec::new(),
            agent_continue: false,
            pending_resume_id: None,
            pending_resume_binary: None,
            pending_resume_provider: None,
            pending_resume_args: Vec::new(),
            pending_resume_continue: false,
            created_at: glib::DateTime::now_local()
                .map(|dt| dt.to_unix())
                .unwrap_or(0),
            cwd: None,
            group_id: DEFAULT_GROUP.to_string(),
        }
    }

    pub fn new_browser(title: String) -> Self {
        Self {
            session_type: SessionType::Browser,
            ..Self::new(title)
        }
    }
}

use gtk4::glib;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_new_defaults() {
        let session = Session::new("Test Tab".to_string());

        assert_eq!(session.title, "Test Tab");
        assert_eq!(session.status, SessionStatus::Idle);
        assert_eq!(session.session_type, SessionType::Shell);
        assert_eq!(session.agent_provider, None);
        assert_eq!(session.agent_pid, None);
        assert_eq!(session.agent_session_id, None);
        assert_eq!(session.agent_binary, None);
        assert!(session.agent_args.is_empty());
        assert!(!session.agent_continue);
        assert_eq!(session.pending_resume_id, None);
        assert_eq!(session.pending_resume_binary, None);
        assert_eq!(session.pending_resume_provider, None);
        assert!(session.pending_resume_args.is_empty());
        assert!(!session.pending_resume_continue);
        assert_eq!(session.cwd, None);
        assert_eq!(session.group_id, DEFAULT_GROUP);
        assert!(!session.id.is_empty());
        assert!(uuid::Uuid::parse_str(&session.id).is_ok());
    }

    #[test]
    fn session_type_default_is_shell() {
        assert_eq!(SessionType::default(), SessionType::Shell);
    }

    #[test]
    fn session_new_browser_type() {
        let session = Session::new_browser("https://example.com".to_string());
        assert_eq!(session.session_type, SessionType::Browser);
        assert_eq!(session.title, "https://example.com");
    }

    #[test]
    fn session_status_labels() {
        assert_eq!(SessionStatus::Idle.label(), "Idle");
        assert_eq!(SessionStatus::Running.label(), "Running");
        assert_eq!(SessionStatus::NeedsInput.label(), "Needs input");
        assert_eq!(SessionStatus::Completed.label(), "Completed");
        assert_eq!(SessionStatus::Error.label(), "Error");
        assert_eq!(SessionStatus::Exited.label(), "Exited");
    }

    #[test]
    fn session_status_css_classes() {
        assert_eq!(SessionStatus::Idle.css_class(), "status-pill--idle");
        assert_eq!(SessionStatus::Running.css_class(), "status-pill--running");
        assert_eq!(SessionStatus::NeedsInput.css_class(), "status-pill--needs-input");
        assert_eq!(SessionStatus::Completed.css_class(), "status-pill--completed");
        assert_eq!(SessionStatus::Error.css_class(), "status-pill--error");
        assert_eq!(SessionStatus::Exited.css_class(), "status-pill--idle");
    }
}
