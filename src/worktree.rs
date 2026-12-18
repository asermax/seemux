use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

/// Metadata linking a seemux session tab to a managed Git worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub path: String,
    pub repo_root: String,
    pub branch: String,
}

/// Output of creating a worktree: persisted metadata plus the initial terminal CWD
/// (which preserves monorepo subdirectories when applicable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedWorktree {
    pub info: WorktreeInfo,
    pub working_dir: String,
}

/// Dirty/unpushed inspection result shown before closing a worktree tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WorktreeStatus {
    pub exists: bool,
    pub dirty_files: usize,
    pub unpushed_commits: usize,
}

impl WorktreeStatus {
    pub fn has_warning(&self) -> bool {
        self.exists && (self.dirty_files > 0 || self.unpushed_commits > 0)
    }

    pub fn warning_summary(&self) -> Option<String> {
        if !self.has_warning() {
            return None;
        }

        let mut parts = Vec::new();
        if self.dirty_files > 0 {
            let noun = if self.dirty_files == 1 { "file" } else { "files" };
            parts.push(format!("{} uncommitted {noun}", self.dirty_files));
        }
        if self.unpushed_commits > 0 {
            let noun = if self.unpushed_commits == 1 { "commit" } else { "commits" };
            parts.push(format!("{} unpushed {noun}", self.unpushed_commits));
        }

        Some(parts.join(" • "))
    }
}

/// Default directory where managed worktrees are stored:
/// `$XDG_DATA_HOME/seemux/worktrees` (fallback `~/.local/share/seemux/worktrees`).
pub fn default_base_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("seemux")
        .join("worktrees")
}

/// Resolve the worktree base directory, honoring an optional config override.
pub fn resolve_base_dir(config_override: Option<&str>) -> PathBuf {
    let home = std::env::var("HOME").ok();
    if let Some(raw) = config_override
        && let Some(expanded) = expand_home(raw, home.as_deref())
    {
        return PathBuf::from(expanded);
    }
    default_base_dir()
}

fn expand_home(raw: &str, home: Option<&str>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed == "~" {
        home.filter(|h| !h.is_empty())
            .map(|h| h.to_string())
            .or_else(|| Some(trimmed.to_string()))
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        match home.filter(|h| !h.is_empty()) {
            Some(h) => Some(format!("{}/{}", h.trim_end_matches('/'), rest)),
            None => Some(trimmed.to_string()),
        }
    } else {
        Some(trimmed.to_string())
    }
}

/// Convert a branch or repository name into a safe single-segment directory slug.
pub fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;

    for ch in raw.chars() {
        let valid = ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-';
        if valid {
            if ch == '-' {
                if !prev_dash {
                    out.push('-');
                    prev_dash = true;
                }
            } else {
                out.push(ch);
                prev_dash = false;
            }
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }

    let trimmed = out.trim_matches(|c| c == '-' || c == '.');
    if trimmed.is_empty() {
        "worktree".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Deterministic 8-hex-character FNV-1a hash of a path string to prevent
/// bucket collisions between identically-named repositories in different parents.
fn short_path_hash(path: &Path) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (hash >> 32) as u32 ^ (hash as u32))
}

/// Compute the per-repository bucket folder name (`<repo>-<hash8>`).
pub fn repo_bucket_name(repo_root: &Path) -> String {
    let name = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .map(sanitize_slug)
        .unwrap_or_else(|| "repo".to_string());
    format!("{name}-{}", short_path_hash(repo_root))
}

/// Generate a unique default branch name for quick worktree creation (`wt/<YYYYMMDD-HHMMSS>-<4hex>`).
pub fn generate_auto_branch_name() -> String {
    let short_id = &uuid::Uuid::new_v4().simple().to_string()[..4];
    let stamp = gtk4::glib::DateTime::now_local()
        .and_then(|dt| dt.format("%Y%m%d-%H%M%S"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "session".to_string());
    format!("wt/{stamp}-{short_id}")
}

/// Pick a non-existing directory path inside `bucket_dir` for the given branch.
fn unique_worktree_path(bucket_dir: &Path, branch: &str) -> PathBuf {
    let slug = sanitize_slug(branch);
    let candidate = bucket_dir.join(&slug);
    if !candidate.exists() {
        return candidate;
    }

    for n in 2..=9999 {
        let numbered = bucket_dir.join(format!("{slug}-{n}"));
        if !numbered.exists() {
            return numbered;
        }
    }

    bucket_dir.join(format!("{slug}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]))
}

/// Parse `git worktree list --porcelain` into `(worktree_path, optional_local_branch)`.
pub fn parse_worktree_list_porcelain(output: &str) -> Vec<(String, Option<String>)> {
    let mut entries = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_branch: Option<String> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if let Some(path) = current_path.take() {
                entries.push((path, current_branch.take()));
            }
            continue;
        }

        if let Some(path) = trimmed.strip_prefix("worktree ") {
            if let Some(prev_path) = current_path.replace(path.to_string()) {
                entries.push((prev_path, current_branch.take()));
            }
        } else if let Some(branch_ref) = trimmed.strip_prefix("branch ") {
            let short = branch_ref.strip_prefix("refs/heads/").unwrap_or(branch_ref);
            current_branch = Some(short.to_string());
        }
    }

    if let Some(path) = current_path {
        entries.push((path, current_branch));
    }

    entries
}

fn git_stderr(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        stderr
    } else {
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

/// Resolve the primary repository root and optional subdirectory relative to the worktree root.
pub fn resolve_repo_context(dir: &Path) -> Result<(PathBuf, Option<PathBuf>), String> {
    if !dir.is_dir() {
        return Err(format!("Directory does not exist: {}", dir.display()));
    }

    let top_out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(dir)
        .output()
        .map_err(|e| format!("Failed to run git: {e}"))?;

    if !top_out.status.success() {
        return Err("Group directory is not a Git repository".to_string());
    }

    let toplevel_str = String::from_utf8_lossy(&top_out.stdout).trim().to_string();
    let toplevel = PathBuf::from(&toplevel_str);

    // Compute relative subdirectory inside the repository (for monorepo groups).
    let rel_subdir = match (fs::canonicalize(dir), fs::canonicalize(&toplevel)) {
        (Ok(canon_dir), Ok(canon_top)) => canon_dir
            .strip_prefix(&canon_top)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from),
        _ => None,
    };

    // Prefer the main worktree root from `git worktree list --porcelain` (first entry)
    // so creating a worktree from a group pointing at a linked worktree still anchors to the main repo.
    let main_root = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(&toplevel)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            parse_worktree_list_porcelain(&text)
                .into_iter()
                .next()
                .map(|(p, _)| PathBuf::from(p))
        })
        .unwrap_or(toplevel);

    Ok((main_root, rel_subdir))
}

/// Create a new Git worktree for `group_dir` under `base_dir`.
pub fn create_worktree(
    group_dir: &Path,
    branch_input: Option<&str>,
    base_ref: Option<&str>,
    base_dir: &Path,
) -> Result<CreatedWorktree, String> {
    let (repo_root, rel_subdir) = resolve_repo_context(group_dir)?;

    let branch = branch_input
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(generate_auto_branch_name);

    let base_ref = base_ref.map(str::trim).filter(|s| !s.is_empty());

    // Validate branch name syntax before calling worktree add.
    let check_ref = Command::new("git")
        .args(["check-ref-format", "--branch", &branch])
        .current_dir(&repo_root)
        .output()
        .map_err(|e| format!("Failed to validate branch name: {e}"))?;

    if !check_ref.status.success() {
        return Err(format!("Invalid Git branch name: '{branch}'"));
    }

    // Check if the branch is already checked out in another worktree.
    if let Ok(list_out) = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(&repo_root)
        .output()
        && list_out.status.success()
    {
        let text = String::from_utf8_lossy(&list_out.stdout);
        for (existing_path, existing_branch) in parse_worktree_list_porcelain(&text) {
            if existing_branch.as_deref() == Some(branch.as_str()) {
                let display = crate::session::manager::display_path(&existing_path);
                return Err(format!(
                    "Branch '{branch}' is already checked out at {display}"
                ));
            }
        }
    }

    let bucket_dir = base_dir.join(repo_bucket_name(&repo_root));
    fs::create_dir_all(&bucket_dir)
        .map_err(|e| format!("Failed to create worktree directory {}: {e}", bucket_dir.display()))?;

    let wt_path = unique_worktree_path(&bucket_dir, &branch);
    let wt_path_str = wt_path.to_string_lossy().to_string();

    let branch_ref = format!("refs/heads/{branch}");
    let branch_exists = Command::new("git")
        .args(["show-ref", "--verify", "--quiet", &branch_ref])
        .current_dir(&repo_root)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let mut cmd = Command::new("git");
    cmd.current_dir(&repo_root);

    if branch_exists {
        if base_ref.is_some() {
            return Err(format!(
                "Branch '{branch}' already exists — leave Base ref empty to check it out"
            ));
        }
        cmd.args(["worktree", "add", &wt_path_str, &branch]);
    } else {
        cmd.args(["worktree", "add", "-b", &branch, &wt_path_str]);
        if let Some(base) = base_ref {
            cmd.arg(base);
        }
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run git worktree add: {e}"))?;

    if !output.status.success() {
        let msg = git_stderr(&output);
        return Err(if msg.is_empty() {
            "git worktree add failed".to_string()
        } else {
            msg
        });
    }

    let working_dir = rel_subdir
        .map(|rel| wt_path.join(rel))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| wt_path.clone())
        .to_string_lossy()
        .to_string();

    Ok(CreatedWorktree {
        info: WorktreeInfo {
            path: wt_path_str,
            repo_root: repo_root.to_string_lossy().to_string(),
            branch,
        },
        working_dir,
    })
}

/// Inspect a worktree for uncommitted changes or unpushed/unmerged commits.
pub fn inspect_worktree_status(info: &WorktreeInfo) -> WorktreeStatus {
    let wt_path = Path::new(&info.path);
    if !wt_path.is_dir() {
        return WorktreeStatus::default();
    }

    let dirty_files = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(wt_path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count()
        })
        .unwrap_or(0);

    // Prefer upstream tracking branch (`@{u}..HEAD`); if none is configured yet,
    // compare against the main repo's current HEAD so local commits made in the worktree are caught.
    let unpushed_commits = Command::new("git")
        .args(["rev-list", "--count", "@{u}..HEAD"])
        .current_dir(wt_path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<usize>().ok())
        .unwrap_or_else(|| {
            let repo_head = Command::new("git")
                .args(["rev-parse", "--verify", "--quiet", "HEAD"])
                .current_dir(&info.repo_root)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty());

            let Some(base_sha) = repo_head else {
                return 0;
            };

            let range = format!("{base_sha}..HEAD");
            Command::new("git")
                .args(["rev-list", "--count", &range])
                .current_dir(wt_path)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<usize>().ok())
                .unwrap_or(0)
        });

    WorktreeStatus {
        exists: true,
        dirty_files,
        unpushed_commits,
    }
}

/// Remove a managed Git worktree and optionally delete its local branch.
pub fn remove_worktree(
    info: &WorktreeInfo,
    force: bool,
    delete_branch: bool,
) -> Result<(), String> {
    let wt_path = Path::new(&info.path);
    let repo_root = Path::new(&info.repo_root);

    if wt_path.exists() {
        let mut cmd = Command::new("git");
        cmd.current_dir(repo_root).args(["worktree", "remove"]);
        if force {
            cmd.arg("--force");
        }
        cmd.arg(&info.path);

        let out = cmd
            .output()
            .map_err(|e| format!("Failed to run git worktree remove: {e}"))?;

        if !out.status.success() {
            let msg = git_stderr(&out);
            return Err(if msg.is_empty() {
                "git worktree remove failed".to_string()
            } else {
                msg
            });
        }
    } else if repo_root.is_dir() {
        let _ = Command::new("git")
            .args(["worktree", "prune"])
            .current_dir(repo_root)
            .output();
    }

    // Best-effort cleanup of empty repo bucket directory.
    if let Some(parent) = wt_path.parent() {
        let _ = fs::remove_dir(parent);
    }

    if delete_branch && repo_root.is_dir() {
        let flag = if force { "-D" } else { "-d" };
        let out = Command::new("git")
            .args(["branch", flag, &info.branch])
            .current_dir(repo_root)
            .output()
            .map_err(|e| format!("Worktree removed, but failed to delete branch: {e}"))?;

        if !out.status.success() {
            let msg = git_stderr(&out);
            return Err(format!(
                "Worktree removed, but could not delete branch '{}': {msg}",
                info.branch
            ));
        }
    }

    Ok(())
}

/// Asynchronous wrapper around [`create_worktree`] for the GTK main thread.
pub fn create_worktree_async<F: Fn(Result<CreatedWorktree, String>) + 'static>(
    group_dir: PathBuf,
    branch_input: Option<String>,
    base_ref: Option<String>,
    base_dir: PathBuf,
    callback: F,
) {
    crate::git::run_async(
        move || create_worktree(&group_dir, branch_input.as_deref(), base_ref.as_deref(), &base_dir),
        callback,
    );
}

/// Asynchronous wrapper around [`inspect_worktree_status`] for the GTK main thread.
pub fn inspect_worktree_status_async<F: Fn(WorktreeStatus) + 'static>(
    info: WorktreeInfo,
    callback: F,
) {
    crate::git::run_async(move || inspect_worktree_status(&info), callback);
}

/// Asynchronous wrapper around [`remove_worktree`] for the GTK main thread.
pub fn remove_worktree_async<F: Fn(Result<(), String>) + 'static>(
    info: WorktreeInfo,
    force: bool,
    delete_branch: bool,
    callback: F,
) {
    crate::git::run_async(
        move || remove_worktree(&info, force, delete_branch),
        callback,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_git_repo(dir: &Path) {
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .output()
                .expect("git command should run");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run(&["init", "-b", "main"]);
        fs::write(dir.join("README.md"), "# test\n").unwrap();
        fs::create_dir_all(dir.join("packages/api")).unwrap();
        fs::write(dir.join("packages/api/index.txt"), "api\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "initial commit"]);
    }

    #[test]
    fn sanitize_slug_normalizes_branch_names() {
        assert_eq!(sanitize_slug("feat/auth-flow"), "feat-auth-flow");
        assert_eq!(sanitize_slug("  fix///weird  name!! "), "fix-weird-name");
        assert_eq!(sanitize_slug("...---..."), "worktree");
        assert_eq!(sanitize_slug("release_1.2.3"), "release_1.2.3");
    }

    #[test]
    fn repo_bucket_name_disambiguates_same_folder_name() {
        let a = repo_bucket_name(Path::new("/home/alice/work/api"));
        let b = repo_bucket_name(Path::new("/home/alice/personal/api"));
        assert!(a.starts_with("api-"));
        assert!(b.starts_with("api-"));
        assert_ne!(a, b);
    }

    #[test]
    fn parse_worktree_list_porcelain_extracts_paths_and_branches() {
        let sample = "\
worktree /tmp/repo
HEAD 1111111
branch refs/heads/main

worktree /tmp/wt/feat-a
HEAD 2222222
branch refs/heads/feat/a

worktree /tmp/wt/detached
HEAD 3333333
detached
";
        let parsed = parse_worktree_list_porcelain(sample);
        assert_eq!(
            parsed,
            vec![
                ("/tmp/repo".to_string(), Some("main".to_string())),
                ("/tmp/wt/feat-a".to_string(), Some("feat/a".to_string())),
                ("/tmp/wt/detached".to_string(), None),
            ]
        );
    }

    #[test]
    fn create_worktree_rejects_non_git_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();

        let err = create_worktree(tmp.path(), Some("feat/test"), None, base.path()).unwrap_err();
        assert!(err.contains("not a Git repository"), "unexpected error: {err}");
    }

    #[test]
    fn create_inspect_and_remove_worktree_lifecycle() {
        let repo_tmp = tempfile::tempdir().unwrap();
        let base_tmp = tempfile::tempdir().unwrap();
        init_git_repo(repo_tmp.path());

        let created = create_worktree(
            repo_tmp.path(),
            Some("feat/new-session"),
            None,
            base_tmp.path(),
        )
        .expect("should create worktree");

        assert_eq!(created.info.branch, "feat/new-session");
        assert!(Path::new(&created.info.path).is_dir());
        assert_eq!(created.working_dir, created.info.path);

        // Clean right after creation
        let clean = inspect_worktree_status(&created.info);
        assert!(clean.exists);
        assert_eq!(clean.dirty_files, 0);
        assert_eq!(clean.unpushed_commits, 0);
        assert!(!clean.has_warning());
        assert_eq!(clean.warning_summary(), None);

        // Dirty file detected
        fs::write(Path::new(&created.info.path).join("scratch.txt"), "wip").unwrap();
        let dirty = inspect_worktree_status(&created.info);
        assert_eq!(dirty.dirty_files, 1);
        assert!(dirty.has_warning());
        assert_eq!(
            dirty.warning_summary().as_deref(),
            Some("1 uncommitted file")
        );

        // Force-remove worktree and delete local branch
        remove_worktree(&created.info, true, true).expect("should remove worktree and branch");
        assert!(!Path::new(&created.info.path).exists());

        // Branch should be gone
        let branch_exists = Command::new("git")
            .args(["show-ref", "--verify", "--quiet", "refs/heads/feat/new-session"])
            .current_dir(repo_tmp.path())
            .status()
            .unwrap()
            .success();
        assert!(!branch_exists);
    }

    #[test]
    fn create_worktree_auto_names_and_preserves_monorepo_subdir() {
        let repo_tmp = tempfile::tempdir().unwrap();
        let base_tmp = tempfile::tempdir().unwrap();
        init_git_repo(repo_tmp.path());

        let subdir = repo_tmp.path().join("packages/api");
        let created = create_worktree(&subdir, None, None, base_tmp.path())
            .expect("should create worktree from subdir");

        assert!(created.info.branch.starts_with("wt/"));
        assert!(created.working_dir.ends_with("packages/api"));
        assert!(Path::new(&created.working_dir).is_dir());
    }

    #[test]
    fn create_worktree_checks_out_existing_free_branch_and_rejects_in_use_branch() {
        let repo_tmp = tempfile::tempdir().unwrap();
        let base_tmp = tempfile::tempdir().unwrap();
        init_git_repo(repo_tmp.path());

        // Create an existing free branch
        let status = Command::new("git")
            .args(["branch", "existing-feat"])
            .current_dir(repo_tmp.path())
            .status()
            .unwrap();
        assert!(status.success());

        // Reject if user passes base_ref for an already-existing branch
        let err = create_worktree(
            repo_tmp.path(),
            Some("existing-feat"),
            Some("main"),
            base_tmp.path(),
        )
        .unwrap_err();
        assert!(err.contains("already exists"), "unexpected error: {err}");

        // Succeeds when base_ref is empty
        let created = create_worktree(
            repo_tmp.path(),
            Some("existing-feat"),
            None,
            base_tmp.path(),
        )
        .expect("should check out existing free branch");
        assert_eq!(created.info.branch, "existing-feat");

        // Rejects branch already checked out in another worktree
        let err = create_worktree(
            repo_tmp.path(),
            Some("existing-feat"),
            None,
            base_tmp.path(),
        )
        .unwrap_err();
        assert!(err.contains("already checked out"), "unexpected error: {err}");
    }

    #[test]
    fn inspect_worktree_detects_local_commits_ahead_of_repo_head() {
        let repo_tmp = tempfile::tempdir().unwrap();
        let base_tmp = tempfile::tempdir().unwrap();
        init_git_repo(repo_tmp.path());

        let created = create_worktree(
            repo_tmp.path(),
            Some("feat/ahead"),
            None,
            base_tmp.path(),
        )
        .unwrap();

        fs::write(Path::new(&created.info.path).join("work.txt"), "hello").unwrap();
        let add = Command::new("git")
            .args(["add", "work.txt"])
            .current_dir(&created.info.path)
            .status()
            .unwrap();
        assert!(add.success());

        let commit = Command::new("git")
            .args(["commit", "-m", "local work"])
            .current_dir(&created.info.path)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .unwrap();
        assert!(commit.success());

        let status = inspect_worktree_status(&created.info);
        assert_eq!(status.dirty_files, 0);
        assert_eq!(status.unpushed_commits, 1);
        assert!(status.has_warning());
        assert_eq!(
            status.warning_summary().as_deref(),
            Some("1 unpushed commit")
        );
    }
}
