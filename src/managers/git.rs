use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::managers::{apply_no_window, sanitize_slug};
use crate::types::{GitCommit, GitFileStatus, GitStatus};

#[derive(Debug, Clone)]
pub enum GitRequest {
    Refresh { cwd: String },
    StageFile { cwd: String, path: String },
    StageAll { cwd: String },
    UnstageFile { cwd: String, path: String },
    UnstageAll { cwd: String },
    DiscardFile { cwd: String, path: String },
    Commit { cwd: String, message: String, stage_all: bool },
    Checkout { cwd: String, branch: String },
    Push { cwd: String },
    Pull { cwd: String },
    Stash { cwd: String, message: Option<String> },
    StashPop { cwd: String },
    FileDiff { cwd: String, path: String, staged: bool },
    CommitDiff { cwd: String, hash: String, title: String },
}

#[derive(Debug, Clone)]
pub enum GitEvent {
    Snapshot {
        cwd: String,
        status: GitStatus,
        commits: Vec<GitCommit>,
        branches: Vec<String>,
    },
    DiffLoaded {
        title: String,
        file_path: Option<String>,
        diff: String,
        staged: bool,
    },
    Notice {
        message: String,
        is_error: bool,
    },
}

pub struct GitWorker {
    tx: Sender<GitRequest>,
    rx: Receiver<GitEvent>,
}

impl GitWorker {
    pub fn new(ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<GitRequest>();
        let (evt_tx, evt_rx) = mpsc::channel::<GitEvent>();

        std::thread::spawn(move || {
            while let Ok(mut req) = req_rx.recv() {
                // Coalesce burst Refresh requests so slow monorepos never back up the queue
                if matches!(req, GitRequest::Refresh { .. }) {
                    while let Ok(next_req) = req_rx.try_recv() {
                        if matches!(next_req, GitRequest::Refresh { .. }) {
                            req = next_req;
                        } else {
                            handle_git_request(req, &evt_tx);
                            req = next_req;
                        }
                    }
                }
                handle_git_request(req, &evt_tx);
                ctx.request_repaint();
            }
        });

        Self {
            tx: req_tx,
            rx: evt_rx,
        }
    }

    pub fn send(&self, req: GitRequest) {
        let _ = self.tx.send(req);
    }

    pub fn poll(&self) -> Vec<GitEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

/// Validates Git commit OIDs (prevents `--output=...` or `--upload-pack` flag injection!)
pub fn is_valid_git_oid(hash: &str) -> bool {
    let len = hash.len();
    (4..=64).contains(&len) && hash.chars().all(|c| c.is_ascii_hexdigit())
}

/// Validates Git branch names against leading `-` option injection and path traversal
pub fn is_safe_branch_name(branch: &str) -> bool {
    let b = branch.trim();
    !b.is_empty()
        && !b.eq_ignore_ascii_case("HEAD")
        && !b.starts_with('-')
        && !b.contains("..")
        && !b.contains('\0')
        && !b.contains(' ')
        && !b.ends_with(".lock")
}

/// Verifies `rel_path` stays strictly inside `repo_root` and is not a symlink escape
pub fn resolve_safe_repo_file(repo_root: &str, rel_path: &str) -> Option<PathBuf> {
    if rel_path.is_empty() || rel_path.contains('\0') || Path::new(rel_path).is_absolute() {
        return None;
    }
    for comp in Path::new(rel_path).components() {
        if matches!(
            comp,
            std::path::Component::ParentDir | std::path::Component::Prefix(_)
        ) {
            return None;
        }
    }
    let root = Path::new(repo_root);
    let candidate = root.join(rel_path);
    if let Ok(meta) = fs::symlink_metadata(&candidate) {
        if meta.file_type().is_symlink() {
            return None;
        }
    }
    if candidate.exists() {
        let canon_root = root.canonicalize().ok()?;
        let canon_file = candidate.canonicalize().ok()?;
        if !canon_file.starts_with(&canon_root) {
            return None;
        }
    }
    Some(candidate)
}

/// Safe argument-array execution of `git` with `--no-optional-locks` and `GIT_TERMINAL_PROMPT=0`
/// so background polling never locks `.git/index.lock` or hangs on credential prompts!
fn run_git_opts(cwd: &str, read_only_no_locks: bool, args: &[&str]) -> Result<String, String> {
    let dir = Path::new(cwd);
    if !dir.exists() {
        return Err("Directory does not exist".to_string());
    }

    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");
    if read_only_no_locks {
        cmd.arg("--no-optional-locks");
    }
    cmd.args(args);
    apply_no_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            if out.status.success() {
                Ok(String::from_utf8_lossy(&out.stdout).to_string())
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                Err(if !stderr.is_empty() {
                    stderr
                } else if !stdout.is_empty() {
                    stdout
                } else {
                    format!("git {:?} exited with {}", args.first(), out.status)
                })
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

fn run_git(cwd: &str, args: &[&str]) -> Result<String, String> {
    run_git_opts(cwd, false, args)
}

fn get_repo_root(cwd: &str) -> Option<String> {
    run_git_opts(cwd, true, &["rev-parse", "--show-toplevel"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn handle_git_request(req: GitRequest, tx: &Sender<GitEvent>) {
    let mut refresh_cwd: Option<String> = None;

    match req {
        GitRequest::Refresh { cwd } => {
            refresh_cwd = Some(cwd);
        }
        GitRequest::StageFile { cwd, path } => {
            if let Some(root) = get_repo_root(&cwd) {
                if let Err(e) = run_git(&root, &["add", "--", &path]) {
                    let _ = tx.send(GitEvent::Notice {
                        message: e,
                        is_error: true,
                    });
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::StageAll { cwd } => {
            if let Some(root) = get_repo_root(&cwd) {
                if let Err(e) = run_git(&root, &["add", "-A"]) {
                    let _ = tx.send(GitEvent::Notice {
                        message: e,
                        is_error: true,
                    });
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::UnstageFile { cwd, path } => {
            if let Some(root) = get_repo_root(&cwd) {
                if run_git(&root, &["reset", "HEAD", "--", &path]).is_err() {
                    // Unborn HEAD repository fallback
                    let _ = run_git(&root, &["rm", "--cached", "--", &path]);
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::UnstageAll { cwd } => {
            if let Some(root) = get_repo_root(&cwd) {
                if run_git(&root, &["reset"]).is_err() {
                    let _ = run_git(&root, &["rm", "-r", "--cached", "."]);
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::DiscardFile { cwd, path } => {
            if let Some(root) = get_repo_root(&cwd) {
                // Check if file is tracked first so transient index locks NEVER delete tracked files!
                let is_tracked =
                    run_git_opts(&root, true, &["ls-files", "--error-unmatch", "--", &path])
                        .is_ok();
                if is_tracked {
                    if let Err(e) = run_git(&root, &["checkout", "--", &path]) {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Discard failed: {e}"),
                            is_error: true,
                        });
                    }
                } else if let Some(safe_file) = resolve_safe_repo_file(&root, &path) {
                    if safe_file.is_file() {
                        let _ = fs::remove_file(safe_file);
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::Commit {
            cwd,
            message,
            stage_all,
        } => {
            if let Some(root) = get_repo_root(&cwd) {
                if stage_all {
                    let _ = run_git(&root, &["add", "-A"]);
                }
                match run_git(&root, &["commit", "-m", &message]) {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Committed changes cleanly".to_string(),
                            is_error: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Commit failed: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::Checkout { cwd, branch } => {
            if !is_safe_branch_name(&branch) {
                let _ = tx.send(GitEvent::Notice {
                    message: "Rejected invalid branch name".to_string(),
                    is_error: true,
                });
            } else if let Some(root) = get_repo_root(&cwd) {
                match run_git(&root, &["checkout", &branch, "--"]) {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Switched to branch '{branch}'"),
                            is_error: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Checkout failed: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::Push { cwd } => {
            if let Some(root) = get_repo_root(&cwd) {
                match run_git(&root, &["push"]) {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Pushed to remote".to_string(),
                            is_error: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Push failed: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::Pull { cwd } => {
            if let Some(root) = get_repo_root(&cwd) {
                match run_git(&root, &["pull"]) {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Pulled latest changes".to_string(),
                            is_error: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Pull failed: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::Stash { cwd, message } => {
            if let Some(root) = get_repo_root(&cwd) {
                let res = if let Some(m) = message.filter(|s| !s.trim().is_empty()) {
                    run_git(&root, &["stash", "push", "-m", &m])
                } else {
                    run_git(&root, &["stash", "push"])
                };
                match res {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Stashed working tree changes".to_string(),
                            is_error: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: e,
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::StashPop { cwd } => {
            if let Some(root) = get_repo_root(&cwd) {
                match run_git(&root, &["stash", "pop"]) {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Popped latest stash".to_string(),
                            is_error: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: e,
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::FileDiff { cwd, path, staged } => {
            if let Some(root) = get_repo_root(&cwd) {
                let diff = if staged {
                    run_git_opts(&root, true, &["diff", "--cached", "--", &path]).unwrap_or_default()
                } else {
                    let raw =
                        run_git_opts(&root, true, &["diff", "--", &path]).unwrap_or_default();
                    if raw.is_empty() {
                        if let Some(safe_full) = resolve_safe_repo_file(&root, &path) {
                            if let Ok(file) = fs::File::open(&safe_full) {
                                let mut buf = Vec::new();
                                let _ = file.take(128 * 1024).read_to_end(&mut buf);
                                let content = String::from_utf8_lossy(&buf);
                                let lines: Vec<String> =
                                    content.lines().map(|l| format!("+{l}")).collect();
                                format!(
                                    "--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n{}",
                                    lines.len(),
                                    lines.join("\n")
                                )
                            } else {
                                raw
                            }
                        } else {
                            "Blocked unsafe or symlinked path".to_string()
                        }
                    } else {
                        raw
                    }
                };
                let _ = tx.send(GitEvent::DiffLoaded {
                    title: path.clone(),
                    file_path: Some(path),
                    diff,
                    staged,
                });
            }
        }
        GitRequest::CommitDiff { cwd, hash, title } => {
            if !is_valid_git_oid(&hash) {
                let _ = tx.send(GitEvent::Notice {
                    message: "Rejected invalid commit hash".to_string(),
                    is_error: true,
                });
            } else if let Some(root) = get_repo_root(&cwd) {
                let diff =
                    run_git_opts(&root, true, &["show", "--stat", "-p", "--end-of-options", &hash])
                        .unwrap_or_else(|e| format!("Error loading commit diff: {e}"));
                let _ = tx.send(GitEvent::DiffLoaded {
                    title,
                    file_path: None,
                    diff,
                    staged: false,
                });
            }
        }
    }

    if let Some(cwd) = refresh_cwd {
        if let Some((status, commits, branches)) = collect_snapshot(&cwd) {
            let _ = tx.send(GitEvent::Snapshot {
                cwd,
                status,
                commits,
                branches,
            });
        }
    }
}

fn collect_snapshot(cwd: &str) -> Option<(GitStatus, Vec<GitCommit>, Vec<String>)> {
    let Some(root) = get_repo_root(cwd) else {
        return Some((
            GitStatus {
                branch: "no-repo".to_string(),
                clean: true,
                ..Default::default()
            },
            Vec::new(),
            Vec::new(),
        ));
    };

    // If a transient error occurs, return None so UI keeps last good snapshot rather than wiping state
    let status = parse_status(&root)?;
    let commits = parse_commits(&root, 20);
    let branches = parse_branches(&root);
    Some((status, commits, branches))
}

fn parse_status(root: &str) -> Option<GitStatus> {
    let out = run_git_opts(root, true, &["status", "--porcelain=v2", "--branch"]).ok()?;

    let mut branch = "HEAD".to_string();
    let mut ahead = 0u32;
    let mut behind = 0u32;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();

    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            branch = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            for tok in rest.split_whitespace() {
                if let Some(a) = tok.strip_prefix('+') {
                    ahead = a.parse().unwrap_or(0);
                } else if let Some(b) = tok.strip_prefix('-') {
                    behind = b.parse().unwrap_or(0);
                }
            }
        } else if line.starts_with("1 ") {
            let parts: Vec<&str> = line.splitn(9, ' ').collect();
            if parts.len() >= 9 {
                let xy = parts[1].as_bytes();
                let path = unquote_git_path(parts[8]);
                if xy.first().copied().unwrap_or(b'.') != b'.' {
                    let c = xy[0] as char;
                    staged.push(GitFileStatus {
                        path: path.clone(),
                        status: c.to_string(),
                        status_text: status_label(c),
                        staged: true,
                    });
                }
                if xy.get(1).copied().unwrap_or(b'.') != b'.' {
                    let c = xy[1] as char;
                    unstaged.push(GitFileStatus {
                        path,
                        status: c.to_string(),
                        status_text: status_label(c),
                        staged: false,
                    });
                }
            }
        } else if line.starts_with("2 ") {
            let parts: Vec<&str> = line.splitn(10, ' ').collect();
            if parts.len() >= 10 {
                let xy = parts[1].as_bytes();
                let raw_dest = parts[9].split('\t').next().unwrap_or(parts[9]);
                let dest = unquote_git_path(raw_dest);
                if xy.first().copied().unwrap_or(b'.') != b'.' {
                    staged.push(GitFileStatus {
                        path: dest.clone(),
                        status: "R".to_string(),
                        status_text: "Renamed".to_string(),
                        staged: true,
                    });
                }
                if xy.get(1).copied().unwrap_or(b'.') != b'.' {
                    unstaged.push(GitFileStatus {
                        path: dest,
                        status: "R".to_string(),
                        status_text: "Renamed".to_string(),
                        staged: false,
                    });
                }
            }
        } else if let Some(rest) = line.strip_prefix("? ") {
            untracked.push(GitFileStatus {
                path: unquote_git_path(rest.trim()),
                status: "?".to_string(),
                status_text: "Untracked".to_string(),
                staged: false,
            });
        } else if line.starts_with("u ") {
            let parts: Vec<&str> = line.splitn(11, ' ').collect();
            if parts.len() >= 11 {
                unstaged.push(GitFileStatus {
                    path: unquote_git_path(parts[10]),
                    status: "U".to_string(),
                    status_text: "Unmerged".to_string(),
                    staged: false,
                });
            }
        }
    }

    let clean = staged.is_empty() && unstaged.is_empty() && untracked.is_empty();
    Some(GitStatus {
        branch,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        clean,
        repo_root: Some(root.to_string()),
    })
}

fn unquote_git_path(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        t[1..t.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        t.to_string()
    }
}

fn status_label(c: char) -> String {
    match c {
        'M' => "Modified",
        'A' => "Added",
        'D' => "Deleted",
        'R' => "Renamed",
        'C' => "Copied",
        'U' => "Unmerged",
        '?' => "Untracked",
        _ => "Changed",
    }
    .to_string()
}

fn parse_commits(root: &str, limit: usize) -> Vec<GitCommit> {
    let fmt = "--format=%H\x1f%h\x1f%an\x1f%ar\x1f%s\x1f%d";
    let limit_str = limit.to_string();
    let Ok(out) = run_git_opts(root, true, &["log", fmt, "-n", &limit_str]) else {
        return Vec::new();
    };

    out.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\x1f').collect();
            if fields.len() >= 5 && !fields[0].is_empty() {
                Some(GitCommit {
                    hash: fields[0].trim().to_string(),
                    short_hash: fields[1].trim().to_string(),
                    author: fields[2].trim().to_string(),
                    date: fields[3].trim().to_string(),
                    message: fields[4].trim().to_string(),
                    refs: fields.get(5).copied().unwrap_or("").trim().to_string(),
                })
            } else {
                None
            }
        })
        .collect()
}

fn parse_branches(root: &str) -> Vec<String> {
    let Ok(out) = run_git_opts(
        root,
        true,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads/"],
    ) else {
        return Vec::new();
    };
    out.lines()
        .map(|l| l.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Resolves the main repository root (even if `base_cwd` is already inside a linked worktree!)
/// so worktrees never nest recursively (`<wt>-worktrees-worktrees`) or overflow `MAX_PATH`!
pub fn provision_git_worktree(base_cwd: &str, raw_slug: &str) -> Result<(String, String), String> {
    let common_git = run_git_opts(base_cwd, true, &["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let main_root = common_git
        .as_deref()
        .and_then(|cg| Path::new(cg).parent().map(|p| p.to_string_lossy().to_string()))
        .or_else(|| get_repo_root(base_cwd))
        .ok_or_else(|| "Selected folder is not inside a Git repository".to_string())?;

    let root_path = Path::new(&main_root);
    let repo_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());
    let parent = root_path
        .parent()
        .unwrap_or_else(|| Path::new(base_cwd));

    let mut safe_slug = sanitize_slug(raw_slug);
    if safe_slug.len() > 24 {
        safe_slug.truncate(24);
        safe_slug = safe_slug.trim_end_matches('-').to_string();
    }
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..6];
    let branch_slug = format!("{safe_slug}-{suffix}");
    let branch_name = format!("aqro/{branch_slug}");

    let wt_base = parent.join(format!("{repo_name}-wt"));
    fs::create_dir_all(&wt_base)
        .map_err(|e| format!("Failed creating worktrees directory: {e}"))?;

    let wt_target = wt_base.join(&branch_slug);
    let wt_str = wt_target.to_string_lossy().to_string();

    run_git(&main_root, &["worktree", "add", "-b", &branch_name, "--", &wt_str])
        .map_err(|e| format!("git worktree add failed: {e}"))?;

    Ok((wt_str, branch_name))
}
