use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};

use crate::managers::projects::normalize_key;
use crate::managers::{apply_no_window, sanitize_slug};
use crate::types::{
    CollisionPeer, CollisionReport, FileCollision, GitCommit, GitFileStatus, GitStatus,
};

#[derive(Debug, Clone)]
pub struct GitWorktreeInfo {
    pub path: String,
    pub branch: String,
    pub head: String,
    pub is_main: bool,
    pub is_bare: bool,
    pub prunable: bool,
}

#[derive(Debug, Clone)]
pub enum GitRequest {
    Refresh { cwd: String },
    RefreshWorktrees { cwd: String },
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
    RemoveWorktree {
        cwd: String,
        worktree_path: String,
        delete_branch: Option<String>,
    },
    PruneWorktrees { cwd: String },
    WorktreeDiffVsBase {
        cwd: String,
        base_branch: String,
    },
    MergeWorktree {
        cwd: String,
        worktree_path: String,
        branch: String,
        base_branch: String,
        squash: bool,
    },
    PushAndCreatePr {
        cwd: String,
        base_branch: String,
        title: String,
        body: String,
    },
    InspectWorktreeSafety {
        id: String,
        wt_path: String,
        branch: String,
        base_branch: String,
    },
    ApplyHunkPatch {
        cwd: String,
        patch: String,
        cached: bool,
        reverse: bool,
        file_path: String,
        staged: bool,
    },
    ScanFleetCollisions {
        cwds: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub enum GitEvent {
    Snapshot {
        cwd: String,
        status: GitStatus,
        commits: Vec<GitCommit>,
        branches: Vec<String>,
    },
    Worktrees {
        cwd: String,
        worktrees: Vec<GitWorktreeInfo>,
    },
    DiffLoaded {
        cwd: String,
        title: String,
        file_path: Option<String>,
        diff: String,
        staged: bool,
    },
    CommitSucceeded {
        cwd: String,
    },
    Notice {
        message: String,
        is_error: bool,
    },
    WorktreeSafetyReport {
        id: String,
        wt_path: String,
        branch: String,
        dirty_count: usize,
        unmerged_commits: usize,
    },
    CollisionsUpdated(CollisionReport),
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
            let mut queue = VecDeque::new();
            while let Ok(first) = req_rx.recv() {
                queue.push_back(first);
                while let Ok(more) = req_rx.try_recv() {
                    queue.push_back(more);
                }

                while let Some(mut req) = queue.pop_front() {
                    // Coalesce consecutive Refresh / RefreshWorktrees / ScanFleetCollisions bursts without ever dropping mutating or diff requests
                    if matches!(req, GitRequest::Refresh { .. }) {
                        while matches!(queue.front(), Some(GitRequest::Refresh { .. })) {
                            if let Some(newer) = queue.pop_front() {
                                req = newer;
                            }
                        }
                    } else if matches!(req, GitRequest::RefreshWorktrees { .. }) {
                        while matches!(queue.front(), Some(GitRequest::RefreshWorktrees { .. })) {
                            if let Some(newer) = queue.pop_front() {
                                req = newer;
                            }
                        }
                    } else if matches!(req, GitRequest::ScanFleetCollisions { .. }) {
                        while matches!(queue.front(), Some(GitRequest::ScanFleetCollisions { .. })) {
                            if let Some(newer) = queue.pop_front() {
                                req = newer;
                            }
                        }
                    }

                    handle_git_request(req, &evt_tx);
                    ctx.request_repaint();

                    while let Ok(more) = req_rx.try_recv() {
                        queue.push_back(more);
                    }
                }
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

/// Validates Git branch names against leading `-` option injection, traversal, and invalid ref syntax
pub fn is_safe_branch_name(branch: &str) -> bool {
    if branch != branch.trim() {
        return false;
    }
    let b = branch;
    !b.is_empty()
        && !b.eq_ignore_ascii_case("HEAD")
        && b != "@"
        && !b.starts_with('-')
        && !b.starts_with('/')
        && !b.ends_with('/')
        && !b.starts_with('.')
        && !b.ends_with('.')
        && !b.contains("..")
        && !b.contains("//")
        && !b.contains("/.")
        && !b.contains("@{")
        && !b.contains('\0')
        && !b.ends_with(".lock")
        && !b.contains(".lock/")
        && !b
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
}

/// Verifies `rel_path` stays strictly inside `repo_root` and is not a symlink or junction escape
pub fn resolve_safe_repo_file(repo_root: &str, rel_path: &str) -> Option<PathBuf> {
    if rel_path.is_empty() || rel_path.contains('\0') || Path::new(rel_path).is_absolute() {
        return None;
    }
    let root = Path::new(repo_root);
    let canon_root = root.canonicalize().ok()?;

    let mut cur = root.to_path_buf();
    for comp in Path::new(rel_path).components() {
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if meta.file_type().is_symlink() {
                        return None;
                    }
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => return None,
        }
    }

    // Verify the deepest existing ancestor canonicalizes inside canon_root (blocks Windows junction escapes)
    let mut check = cur.as_path();
    loop {
        if check.exists() {
            let canon_check = check.canonicalize().ok()?;
            if !canon_check.starts_with(&canon_root) {
                return None;
            }
            break;
        }
        match check.parent() {
            Some(p) if p != check => check = p,
            _ => return None,
        }
    }

    Some(cur)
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
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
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

fn run_git_raw(cwd: &str, read_only_no_locks: bool, args: &[&str]) -> Result<(i32, String, String), String> {
    let dir = Path::new(cwd);
    if !dir.exists() {
        return Err("Directory does not exist".to_string());
    }

    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    if read_only_no_locks {
        cmd.arg("--no-optional-locks");
    }
    cmd.args(args);
    apply_no_window(&mut cmd);

    match cmd.output() {
        Ok(out) => Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )),
        Err(e) => Err(e.to_string()),
    }
}

fn run_git_stdin(cwd: &str, args: &[&str], stdin_data: &[u8]) -> Result<String, String> {
    let dir = Path::new(cwd);
    if !dir.exists() {
        return Err("Directory does not exist".to_string());
    }

    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    cmd.args(args);
    apply_no_window(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stdin_pipe = child.stdin.take();

    let out_res = std::thread::scope(|s| {
        if let Some(mut pipe) = stdin_pipe.take() {
            s.spawn(move || {
                let _ = pipe.write_all(stdin_data);
                let _ = pipe.flush();
                drop(pipe);
            });
        }
        child.wait_with_output()
    });

    match out_res {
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

fn detect_default_base_branch(root: &str) -> Option<String> {
    if let Ok(sym) = run_git_opts(root, true, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) {
        let trimmed = sym.trim();
        if let Some(local) = trimmed.strip_prefix("origin/") {
            if run_git_opts(root, true, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{local}")]).is_ok() {
                return Some(local.to_string());
            }
        }
        if !trimmed.is_empty() && is_safe_branch_name(trimmed) {
            return Some(trimmed.to_string());
        }
    }
    for cand in ["main", "master", "develop", "trunk"] {
        if run_git_opts(root, true, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{cand}")]).is_ok() {
            return Some(cand.to_string());
        }
    }
    for cand in ["origin/main", "origin/master"] {
        if run_git_opts(root, true, &["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{cand}")]).is_ok() {
            return Some(cand.to_string());
        }
    }
    None
}

fn synthetic_untracked_diff(root: &str, path: &str, max_bytes: usize) -> Option<String> {
    let rel = path.trim_end_matches('/');
    let safe_full = resolve_safe_repo_file(root, rel)?;
    if safe_full.is_dir() {
        return Some("(Untracked directory — stage files to inspect diffs)".to_string());
    }
    let file = fs::File::open(&safe_full).ok()?;
    let mut buf = Vec::new();
    let _ = file.take((max_bytes + 1) as u64).read_to_end(&mut buf);
    if buf.iter().take(8192).any(|&b| b == 0) {
        return Some(format!("Binary file ({path}) — preview unavailable"));
    }
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    let content = String::from_utf8_lossy(&buf);
    let lines: Vec<String> = content.lines().map(|l| format!("+{l}")).collect();
    let suffix = if truncated {
        format!("\n... [preview truncated at {} KB]", max_bytes / 1024)
    } else {
        String::new()
    };
    Some(format!(
        "--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n{}{}",
        lines.len(),
        lines.join("\n"),
        suffix
    ))
}

fn compute_file_diff(root: &str, path: &str, staged: bool) -> Result<String, String> {
    if staged {
        if let Some(orig) = find_staged_rename_orig(root, path) {
            run_git_opts(root, true, &["diff", "--cached", "-M", "-C", "--", &orig, path])
        } else {
            run_git_opts(root, true, &["diff", "--cached", "-M", "-C", "--", path])
        }
    } else {
        match run_git_opts(root, true, &["diff", "--", path]) {
            Ok(raw) if !raw.is_empty() => Ok(raw),
            Ok(raw) => {
                let rel = path.trim_end_matches('/');
                let is_untracked = path.ends_with('/')
                    || run_git_opts(
                        root,
                        true,
                        &["ls-files", "--others", "--exclude-standard", "--", rel],
                    )
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if !is_untracked {
                    Ok(raw)
                } else if resolve_safe_repo_file(root, rel).is_some() {
                    Ok(synthetic_untracked_diff(root, path, 256 * 1024).unwrap_or(raw))
                } else {
                    Ok("Blocked unsafe or symlinked path".to_string())
                }
            }
            Err(e) => Err(e),
        }
    }
}

fn parse_hunk_range_spec(spec: &str, expected_prefix: char) -> Result<(usize, usize), String> {
    let body = spec
        .strip_prefix(expected_prefix)
        .ok_or_else(|| format!("Invalid hunk range '{spec}'"))?;
    if let Some((start_s, len_s)) = body.split_once(',') {
        let start = start_s
            .parse::<usize>()
            .map_err(|_| format!("Invalid hunk start line '{start_s}'"))?;
        let len = len_s
            .parse::<usize>()
            .map_err(|_| format!("Invalid hunk line count '{len_s}'"))?;
        Ok((start, len))
    } else {
        let start = body
            .parse::<usize>()
            .map_err(|_| format!("Invalid hunk start line '{body}'"))?;
        Ok((start, 1))
    }
}

fn reverse_file_header_pair(old_hdr: &str, new_hdr: &str) -> (String, String) {
    let rev_old = if new_hdr == "+++ /dev/null" {
        "--- /dev/null".to_string()
    } else if let Some(p) = new_hdr.strip_prefix("+++ b/") {
        format!("--- a/{p}")
    } else if let Some(p) = new_hdr.strip_prefix("+++ ") {
        format!("--- {p}")
    } else {
        old_hdr.to_string()
    };

    let rev_new = if old_hdr == "--- /dev/null" {
        "+++ /dev/null".to_string()
    } else if let Some(p) = old_hdr.strip_prefix("--- a/") {
        format!("+++ b/{p}")
    } else if let Some(p) = old_hdr.strip_prefix("--- ") {
        format!("+++ {p}")
    } else {
        new_hdr.to_string()
    };

    (rev_old, rev_new)
}

/// Builds a pure-Rust unified patch for a single hunk (or subset of hunk lines) compatible with `git apply --unidiff-zero`.
pub fn build_partial_hunk_patch(
    file_header: &str,
    hunk_header: &str,
    raw_lines: &[String],
    reverse: bool,
) -> Result<String, String> {
    if raw_lines.is_empty() {
        return Err("Hunk contains no lines".to_string());
    }

    let trimmed_hdr = hunk_header.trim_end_matches(['\r', '\n']);
    let after_prefix = trimmed_hdr
        .strip_prefix("@@ ")
        .ok_or_else(|| format!("Invalid hunk header: {trimmed_hdr}"))?;
    let (range_part, trailing) = after_prefix
        .split_once(" @@")
        .ok_or_else(|| format!("Malformed hunk header missing closing @@: {trimmed_hdr}"))?;
    let mut range_tokens = range_part.split_whitespace();
    let old_spec = range_tokens
        .next()
        .ok_or_else(|| format!("Missing old range in hunk header: {trimmed_hdr}"))?;
    let new_spec = range_tokens
        .next()
        .ok_or_else(|| format!("Missing new range in hunk header: {trimmed_hdr}"))?;

    let (old_start, _) = parse_hunk_range_spec(old_spec, '-')?;
    let (new_start, _) = parse_hunk_range_spec(new_spec, '+')?;

    let mut old_hdr: Option<String> = None;
    let mut new_hdr: Option<String> = None;
    for line in file_header.lines() {
        let l = line.trim_end_matches('\r');
        if l.starts_with("--- ") {
            old_hdr = Some(l.to_string());
        } else if l.starts_with("+++ ") {
            new_hdr = Some(l.to_string());
        }
    }
    let old_hdr = old_hdr.ok_or_else(|| "Missing '--- ' header in file_header".to_string())?;
    let new_hdr = new_hdr.ok_or_else(|| "Missing '+++ ' header in file_header".to_string())?;

    let mut old_count = 0usize;
    let mut new_count = 0usize;
    let mut has_change = false;
    let mut body = Vec::with_capacity(raw_lines.len());

    for raw in raw_lines {
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            old_count += 1;
            new_count += 1;
            body.push(" ".to_string());
        } else if let Some(rest) = line.strip_prefix(' ') {
            old_count += 1;
            new_count += 1;
            body.push(format!(" {rest}"));
        } else if let Some(rest) = line.strip_prefix('-') {
            has_change = true;
            old_count += 1;
            if reverse {
                body.push(format!("+{rest}"));
            } else {
                body.push(format!("-{rest}"));
            }
        } else if let Some(rest) = line.strip_prefix('+') {
            has_change = true;
            new_count += 1;
            if reverse {
                body.push(format!("-{rest}"));
            } else {
                body.push(format!("+{rest}"));
            }
        } else if line.starts_with('\\') {
            body.push(line.to_string());
        } else {
            return Err(format!("Invalid unified diff line prefix: {line:?}"));
        }
    }

    if !has_change {
        return Err("Hunk contains no added or removed lines".to_string());
    }

    let (final_old_hdr, final_new_hdr, final_old_start, final_old_count, final_new_start, final_new_count) =
        if reverse {
            let (ro, rn) = reverse_file_header_pair(&old_hdr, &new_hdr);
            (ro, rn, new_start, new_count, old_start, old_count)
        } else {
            (old_hdr, new_hdr, old_start, old_count, new_start, new_count)
        };

    let mut patch = String::new();
    patch.push_str(&final_old_hdr);
    patch.push('\n');
    patch.push_str(&final_new_hdr);
    patch.push('\n');
    patch.push_str(&format!(
        "@@ -{final_old_start},{final_old_count} +{final_new_start},{final_new_count} @@{trailing}\n"
    ));
    for line in body {
        patch.push_str(&line);
        patch.push('\n');
    }
    Ok(patch)
}

fn get_repo_root_result(cwd: &str) -> Result<Option<String>, String> {
    let dir = Path::new(cwd);
    if !dir.is_dir() {
        return Ok(None);
    }
    match run_git_opts(cwd, true, &["rev-parse", "--show-toplevel"]) {
        Ok(s) => {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(e) => {
            let lower = e.to_lowercase();
            if lower.contains("not a git repository") || lower.contains("must be run in a work tree") {
                Ok(None)
            } else {
                Err(e)
            }
        }
    }
}

fn get_repo_root(cwd: &str) -> Option<String> {
    get_repo_root_result(cwd).ok().flatten()
}

fn repo_root_or_notice(cwd: &str, tx: &Sender<GitEvent>) -> Option<String> {
    match get_repo_root_result(cwd) {
        Ok(Some(root)) => Some(root),
        Ok(None) => {
            let _ = tx.send(GitEvent::Notice {
                message: "Selected folder is not inside a Git repository".to_string(),
                is_error: true,
            });
            None
        }
        Err(e) => {
            let _ = tx.send(GitEvent::Notice {
                message: e,
                is_error: true,
            });
            None
        }
    }
}

fn is_unborn_head(root: &str) -> bool {
    run_git_opts(root, true, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err()
}

fn find_staged_rename_orig(root: &str, dest_path: &str) -> Option<String> {
    let out = run_git_opts(root, true, &["diff", "--cached", "--name-status", "-M", "-C", "-z"]).ok()?;
    let mut parts = out.split('\0');
    while let Some(status) = parts.next() {
        if status.is_empty() {
            continue;
        }
        if status.starts_with('R') || status.starts_with('C') {
            let orig = parts.next()?;
            let dest = parts.next()?;
            if dest == dest_path {
                return Some(orig.to_string());
            }
        } else {
            let _ = parts.next();
        }
    }
    None
}

fn handle_git_request(req: GitRequest, tx: &Sender<GitEvent>) {
    let mut refresh_cwd: Option<String> = None;

    match req {
        GitRequest::Refresh { cwd } => {
            refresh_cwd = Some(cwd);
        }
        GitRequest::RefreshWorktrees { cwd } => {
            let worktrees = match resolve_main_worktree_root(&cwd) {
                Ok(main_root) => parse_worktrees(&main_root),
                Err(_) => match get_repo_root(&cwd) {
                    Some(root) => parse_worktrees(&root),
                    None => Vec::new(),
                },
            };
            let _ = tx.send(GitEvent::Worktrees { cwd, worktrees });
        }
        GitRequest::StageFile { cwd, path } => {
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let res = if is_unborn_head(&root) {
                    run_git(&root, &["rm", "--cached", "-r", "--", &path])
                } else {
                    run_git(&root, &["reset", "HEAD", "--", &path])
                };
                if let Err(e) = res {
                    let _ = tx.send(GitEvent::Notice {
                        message: format!("Unstage failed: {e}"),
                        is_error: true,
                    });
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::UnstageAll { cwd } => {
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let res = if is_unborn_head(&root) {
                    run_git(&root, &["rm", "-r", "--cached", "--", "."])
                } else {
                    run_git(&root, &["reset"])
                };
                if let Err(e) = res {
                    let _ = tx.send(GitEvent::Notice {
                        message: format!("Unstage all failed: {e}"),
                        is_error: true,
                    });
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::DiscardFile { cwd, path } => {
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let is_unmerged = run_git_opts(&root, true, &["ls-files", "--unmerged", "--", &path])
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if is_unmerged {
                    let _ = tx.send(GitEvent::Notice {
                        message: format!(
                            "Cannot discard unmerged file '{path}' — resolve merge conflict first"
                        ),
                        is_error: true,
                    });
                } else {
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
                    } else {
                        let rel = path.trim_end_matches('/');
                        if let Some(safe_path) = resolve_safe_repo_file(&root, rel) {
                            match fs::symlink_metadata(&safe_path) {
                                Ok(meta) if meta.file_type().is_symlink() => {
                                    let _ = tx.send(GitEvent::Notice {
                                        message: format!("Blocked symlinked path: {path}"),
                                        is_error: true,
                                    });
                                }
                                Ok(meta) if meta.is_dir() => {
                                    if let Err(e) = fs::remove_dir_all(&safe_path) {
                                        let _ = tx.send(GitEvent::Notice {
                                            message: format!("Discard directory failed: {e}"),
                                            is_error: true,
                                        });
                                    }
                                }
                                Ok(meta) if meta.is_file() => {
                                    if let Err(e) = fs::remove_file(&safe_path) {
                                        let _ = tx.send(GitEvent::Notice {
                                            message: format!("Discard file failed: {e}"),
                                            is_error: true,
                                        });
                                    }
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    let _ = tx.send(GitEvent::Notice {
                                        message: format!("Discard failed: {e}"),
                                        is_error: true,
                                    });
                                }
                            }
                        } else {
                            let _ = tx.send(GitEvent::Notice {
                                message: format!("Blocked unsafe or symlinked path: {path}"),
                                is_error: true,
                            });
                        }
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let mut stage_ok = true;
                if stage_all {
                    if let Err(e) = run_git(&root, &["add", "-A"]) {
                        stage_ok = false;
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Stage all failed: {e}"),
                            is_error: true,
                        });
                    }
                }
                if stage_ok {
                    match run_git(&root, &["commit", "-m", &message]) {
                        Ok(_) => {
                            let _ = tx.send(GitEvent::CommitSucceeded { cwd: cwd.clone() });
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
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::Checkout { cwd, branch } => {
            let trimmed_branch = branch.trim();
            if !is_safe_branch_name(trimmed_branch) {
                let _ = tx.send(GitEvent::Notice {
                    message: "Rejected invalid branch name".to_string(),
                    is_error: true,
                });
            } else if let Some(root) = repo_root_or_notice(&cwd, tx) {
                match run_git(&root, &["checkout", trimmed_branch, "--"]) {
                    Ok(_) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Switched to branch '{trimmed_branch}'"),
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let res = if let Some(m) = message.filter(|s| !s.trim().is_empty()) {
                    run_git(&root, &["stash", "push", "-m", &m])
                } else {
                    run_git(&root, &["stash", "push"])
                };
                match res {
                    Ok(out) => {
                        let msg = if out.contains("No local changes to save") {
                            "No local changes to stash"
                        } else {
                            "Stashed working tree changes"
                        };
                        let _ = tx.send(GitEvent::Notice {
                            message: msg.to_string(),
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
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
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                match compute_file_diff(&root, &path, staged) {
                    Ok(diff) => {
                        let _ = tx.send(GitEvent::DiffLoaded {
                            cwd,
                            title: path.clone(),
                            file_path: Some(path),
                            diff,
                            staged,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Diff failed: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
        }
        GitRequest::CommitDiff { cwd, hash, title } => {
            if !is_valid_git_oid(&hash) {
                let _ = tx.send(GitEvent::Notice {
                    message: "Rejected invalid commit hash".to_string(),
                    is_error: true,
                });
            } else if let Some(root) = repo_root_or_notice(&cwd, tx) {
                match run_git_opts(&root, true, &["show", "--stat", "-p", "--end-of-options", &hash]) {
                    Ok(diff) => {
                        let _ = tx.send(GitEvent::DiffLoaded {
                            cwd,
                            title,
                            file_path: None,
                            diff,
                            staged: false,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Error loading commit diff: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
        }
        GitRequest::RemoveWorktree {
            cwd,
            worktree_path,
            delete_branch,
        } => {
            match resolve_main_worktree_root(&cwd) {
                Ok(main_root) => {
                    let target_key = normalize_key(&worktree_path);
                    let wts = parse_worktrees(&main_root);
                    let matched = wts
                        .into_iter()
                        .find(|w| !w.is_main && normalize_key(&w.path) == target_key);
                    if let Some(wt) = matched {
                        let rm_res = if wt.prunable && !Path::new(&wt.path).exists() {
                            run_git(&main_root, &["worktree", "prune"])
                        } else {
                            run_git(&main_root, &["worktree", "remove", "--", &wt.path])
                        };
                        match rm_res {
                            Ok(_) => {
                                let mut msg = format!("Removed worktree '{}'", wt.path);
                                if let Some(br) = delete_branch
                                    .map(|b| b.trim().to_string())
                                    .filter(|b| {
                                        b != "(detached)"
                                            && b != "(bare)"
                                            && is_safe_branch_name(b)
                                    })
                                {
                                    match run_git(&main_root, &["branch", "-d", &br]) {
                                        Ok(_) => msg = format!("Removed worktree and deleted branch '{br}'"),
                                        Err(e) => msg = format!("Removed worktree; kept unmerged branch '{br}' ({e})"),
                                    }
                                }
                                let _ = tx.send(GitEvent::Notice {
                                    message: msg,
                                    is_error: false,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(GitEvent::Notice {
                                    message: format!("Remove worktree failed: {e}"),
                                    is_error: true,
                                });
                            }
                        }
                    } else {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Refused: target is not a removable linked worktree".to_string(),
                            is_error: true,
                        });
                    }
                    let worktrees = parse_worktrees(&main_root);
                    let _ = tx.send(GitEvent::Worktrees {
                        cwd: cwd.clone(),
                        worktrees,
                    });
                }
                Err(e) => {
                    let _ = tx.send(GitEvent::Notice {
                        message: e,
                        is_error: true,
                    });
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::PruneWorktrees { cwd } => {
            match resolve_main_worktree_root(&cwd) {
                Ok(main_root) => {
                    match run_git(&main_root, &["worktree", "prune"]) {
                        Ok(_) => {
                            let _ = tx.send(GitEvent::Notice {
                                message: "Pruned stale worktree metadata".to_string(),
                                is_error: false,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(GitEvent::Notice {
                                message: format!("Worktree prune failed: {e}"),
                                is_error: true,
                            });
                        }
                    }
                    let worktrees = parse_worktrees(&main_root);
                    let _ = tx.send(GitEvent::Worktrees { cwd, worktrees });
                }
                Err(e) => {
                    let _ = tx.send(GitEvent::Notice {
                        message: e,
                        is_error: true,
                    });
                }
            }
        }
        GitRequest::WorktreeDiffVsBase { cwd, base_branch } => {
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let resolved_base = {
                    let b = base_branch.trim();
                    if b.is_empty() {
                        detect_default_base_branch(&root).unwrap_or_else(|| "HEAD".to_string())
                    } else {
                        b.to_string()
                    }
                };
                if resolved_base != "HEAD"
                    && !is_safe_branch_name(&resolved_base)
                    && !is_valid_git_oid(&resolved_base)
                {
                    let _ = tx.send(GitEvent::Notice {
                        message: format!("Rejected invalid base branch '{resolved_base}'"),
                        is_error: true,
                    });
                } else {
                    let base_oid_res = if resolved_base == "HEAD" {
                        run_git_opts(&root, true, &["rev-parse", "--verify", "HEAD"])
                    } else {
                        run_git_opts(
                            &root,
                            true,
                            &["merge-base", "--end-of-options", &resolved_base, "HEAD"],
                        )
                    };
                    match base_oid_res {
                        Ok(mb_raw) => {
                            let mb = mb_raw.trim().to_string();
                            match run_git_opts(
                                &root,
                                true,
                                &["diff", "--no-ext-diff", "--end-of-options", &mb],
                            ) {
                                Ok(mut diff) => {
                                    if let Ok(untracked) = run_git_opts(
                                        &root,
                                        true,
                                        &["ls-files", "--others", "--exclude-standard"],
                                    ) {
                                        for rel in untracked
                                            .lines()
                                            .map(str::trim)
                                            .filter(|l| !l.is_empty())
                                            .take(20)
                                        {
                                            if let Some(chunk) =
                                                synthetic_untracked_diff(&root, rel, 64 * 1024)
                                            {
                                                if !diff.is_empty() && !diff.ends_with('\n') {
                                                    diff.push('\n');
                                                }
                                                diff.push_str(&chunk);
                                                diff.push('\n');
                                            }
                                        }
                                    }
                                    let _ = tx.send(GitEvent::DiffLoaded {
                                        cwd,
                                        title: format!("Worktree vs {resolved_base}"),
                                        file_path: None,
                                        diff,
                                        staged: false,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(GitEvent::Notice {
                                        message: format!("Worktree diff failed: {e}"),
                                        is_error: true,
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(GitEvent::Notice {
                                message: format!(
                                    "Could not resolve merge-base with '{resolved_base}': {e}"
                                ),
                                is_error: true,
                            });
                        }
                    }
                }
            }
        }
        GitRequest::MergeWorktree {
            cwd,
            worktree_path,
            branch,
            base_branch,
            squash,
        } => {
            let src_branch = branch.trim().to_string();
            let dst_branch = base_branch.trim().to_string();
            if !is_safe_branch_name(&src_branch) || !is_safe_branch_name(&dst_branch) {
                let _ = tx.send(GitEvent::Notice {
                    message: "Rejected invalid branch name for merge".to_string(),
                    is_error: true,
                });
            } else if src_branch == dst_branch {
                let _ = tx.send(GitEvent::Notice {
                    message: format!("Source and base branch are both '{src_branch}'"),
                    is_error: true,
                });
            } else {
                let probe = if !worktree_path.trim().is_empty() && Path::new(&worktree_path).is_dir() {
                    worktree_path.as_str()
                } else {
                    cwd.as_str()
                };
                match resolve_main_worktree_root(probe) {
                    Ok(main_root) => {
                        let wt_dirty = if !worktree_path.trim().is_empty()
                            && Path::new(&worktree_path).is_dir()
                        {
                            run_git_opts(&worktree_path, true, &["status", "--porcelain"])
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false)
                        } else {
                            false
                        };
                        if wt_dirty {
                            let _ = tx.send(GitEvent::Notice {
                                message: format!(
                                    "Worktree '{src_branch}' has uncommitted changes — commit or stash before merging"
                                ),
                                is_error: true,
                            });
                        } else {
                            let worktrees = parse_worktrees(&main_root);
                            let target_root = worktrees
                                .iter()
                                .find(|w| !w.is_bare && w.branch == dst_branch)
                                .map(|w| w.path.clone())
                                .unwrap_or_else(|| main_root.clone());

                            let target_dirty = run_git_opts(&target_root, true, &["status", "--porcelain"])
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false);
                            if target_dirty {
                                let _ = tx.send(GitEvent::Notice {
                                    message: format!(
                                        "Target repository '{target_root}' has uncommitted changes — commit or stash before merging"
                                    ),
                                    is_error: true,
                                });
                            } else {
                                let cur_target_branch = run_git_opts(
                                    &target_root,
                                    true,
                                    &["rev-parse", "--abbrev-ref", "HEAD"],
                                )
                                .ok()
                                .map(|s| s.trim().to_string())
                                .unwrap_or_default();

                                let checkout_ok = if cur_target_branch == dst_branch {
                                    Ok(())
                                } else {
                                    run_git(&target_root, &["checkout", &dst_branch, "--"]).map(|_| ())
                                };

                                match checkout_ok {
                                    Ok(()) => {
                                        let merge_res = if squash {
                                            match run_git(&target_root, &["merge", "--squash", &src_branch]) {
                                                Ok(_) => {
                                                    let has_staged = run_git_opts(
                                                        &target_root,
                                                        true,
                                                        &["diff", "--cached", "--quiet"],
                                                    )
                                                    .is_err();
                                                    if has_staged {
                                                        let msg = format!(
                                                            "Squash merge '{src_branch}' into {dst_branch}"
                                                        );
                                                        run_git(&target_root, &["commit", "-m", &msg])
                                                            .map(|_| true)
                                                    } else {
                                                        Ok(false)
                                                    }
                                                }
                                                Err(e) => {
                                                    let _ = run_git(&target_root, &["reset", "--hard", "HEAD"]);
                                                    Err(e)
                                                }
                                            }
                                        } else {
                                            let msg = format!(
                                                "Merge branch '{src_branch}' into {dst_branch}"
                                            );
                                            match run_git(
                                                &target_root,
                                                &["merge", "--no-ff", "-m", &msg, &src_branch],
                                            ) {
                                                Ok(_) => Ok(true),
                                                Err(e) => {
                                                    let _ = run_git(&target_root, &["merge", "--abort"]);
                                                    Err(e)
                                                }
                                            }
                                        };

                                        match merge_res {
                                            Ok(true) => {
                                                let _ = tx.send(GitEvent::Notice {
                                                    message: format!(
                                                        "Merged '{src_branch}' into '{dst_branch}'{}",
                                                        if squash { " (squashed)" } else { "" }
                                                    ),
                                                    is_error: false,
                                                });
                                            }
                                            Ok(false) => {
                                                let _ = tx.send(GitEvent::Notice {
                                                    message: format!(
                                                        "Branch '{src_branch}' has no new changes relative to '{dst_branch}'"
                                                    ),
                                                    is_error: false,
                                                });
                                            }
                                            Err(e) => {
                                                let _ = tx.send(GitEvent::Notice {
                                                    message: format!(
                                                        "Merge '{src_branch}' -> '{dst_branch}' failed (cleanly aborted): {e}"
                                                    ),
                                                    is_error: true,
                                                });
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let _ = tx.send(GitEvent::Notice {
                                            message: format!(
                                                "Failed checking out '{dst_branch}' in '{target_root}': {e}"
                                            ),
                                            is_error: true,
                                        });
                                    }
                                }
                            }
                        }
                        let updated_wts = parse_worktrees(&main_root);
                        let _ = tx.send(GitEvent::Worktrees {
                            cwd: cwd.clone(),
                            worktrees: updated_wts,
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
        GitRequest::PushAndCreatePr {
            cwd,
            base_branch,
            title,
            body,
        } => {
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let mut gh_ver = Command::new("gh");
                gh_ver.arg("--version").stdin(Stdio::null());
                apply_no_window(&mut gh_ver);
                if let Err(e) = gh_ver.output().and_then(|o| {
                    if o.status.success() {
                        Ok(o)
                    } else {
                        Err(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            String::from_utf8_lossy(&o.stderr).trim().to_string(),
                        ))
                    }
                }) {
                    let _ = tx.send(GitEvent::Notice {
                        message: format!("GitHub CLI ('gh') is unavailable: {e}"),
                        is_error: true,
                    });
                } else {
                    let cur_branch = run_git_opts(&root, true, &["rev-parse", "--abbrev-ref", "HEAD"])
                        .ok()
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default();
                    let resolved_base = {
                        let b = base_branch.trim();
                        if b.is_empty() {
                            detect_default_base_branch(&root).unwrap_or_else(|| "main".to_string())
                        } else {
                            b.to_string()
                        }
                    };
                    if !is_safe_branch_name(&cur_branch) || !is_safe_branch_name(&resolved_base) {
                        let _ = tx.send(GitEvent::Notice {
                            message: "Cannot create PR: invalid current or base branch".to_string(),
                            is_error: true,
                        });
                    } else if cur_branch == resolved_base {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!(
                                "Current branch and base branch are both '{cur_branch}'"
                            ),
                            is_error: true,
                        });
                    } else if let Err(e) = run_git(&root, &["push", "-u", "origin", &cur_branch]) {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Push before PR failed: {e}"),
                            is_error: true,
                        });
                    } else {
                        let resolved_title = {
                            let t = title.trim();
                            if !t.is_empty() {
                                t.to_string()
                            } else {
                                run_git_opts(&root, true, &["log", "-1", "--format=%s"])
                                    .ok()
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| cur_branch.clone())
                            }
                        };
                        let mut cmd = Command::new("gh");
                        cmd.current_dir(&root).stdin(Stdio::null()).args([
                            "pr",
                            "create",
                            "--base",
                            &resolved_base,
                            "--head",
                            &cur_branch,
                            "--title",
                            &resolved_title,
                            "--body",
                            &body,
                        ]);
                        apply_no_window(&mut cmd);
                        match cmd.output() {
                            Ok(out) if out.status.success() => {
                                let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
                                let msg = if url.is_empty() {
                                    format!("Created PR for '{cur_branch}' -> '{resolved_base}'")
                                } else {
                                    format!("Created PR: {url}")
                                };
                                let _ = tx.send(GitEvent::Notice {
                                    message: msg,
                                    is_error: false,
                                });
                            }
                            Ok(out) => {
                                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                                let detail = if !stderr.is_empty() { stderr } else { stdout };
                                let _ = tx.send(GitEvent::Notice {
                                    message: format!("gh pr create failed: {detail}"),
                                    is_error: true,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(GitEvent::Notice {
                                    message: format!("Failed spawning gh: {e}"),
                                    is_error: true,
                                });
                            }
                        }
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::InspectWorktreeSafety {
            id,
            wt_path,
            branch,
            base_branch,
        } => {
            let dirty_count = if Path::new(&wt_path).is_dir() {
                run_git_opts(&wt_path, true, &["status", "--porcelain"])
                    .map(|out| out.lines().filter(|l| !l.trim().is_empty()).count())
                    .unwrap_or(0)
            } else {
                0
            };
            let unmerged_commits = if Path::new(&wt_path).is_dir() {
                let target_ref = if is_safe_branch_name(branch.trim()) {
                    branch.trim().to_string()
                } else {
                    "HEAD".to_string()
                };
                let resolved_base = {
                    let b = base_branch.trim();
                    if !b.is_empty() && (b == "HEAD" || is_safe_branch_name(b)) {
                        Some(b.to_string())
                    } else {
                        detect_default_base_branch(&wt_path)
                    }
                };
                if let Some(base) = resolved_base {
                    let range = format!("{base}..{target_ref}");
                    run_git_opts(&wt_path, true, &["rev-list", "--count", &range])
                        .ok()
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or(0)
                } else {
                    0
                }
            } else {
                0
            };
            let _ = tx.send(GitEvent::WorktreeSafetyReport {
                id,
                wt_path,
                branch,
                dirty_count,
                unmerged_commits,
            });
        }
        GitRequest::ApplyHunkPatch {
            cwd,
            patch,
            cached,
            reverse,
            file_path,
            staged,
        } => {
            if let Some(root) = repo_root_or_notice(&cwd, tx) {
                let mut args = vec!["apply", "--unidiff-zero"];
                if cached {
                    args.push("--cached");
                }
                if reverse {
                    args.push("-R");
                }
                args.push("-");
                match run_git_stdin(&root, &args, patch.as_bytes()) {
                    Ok(_) => {
                        let action_label = match (cached, reverse) {
                            (true, false) => "Staged hunk",
                            (true, true) => "Unstaged hunk",
                            (false, true) => "Discarded hunk",
                            (false, false) => "Applied hunk",
                        };
                        let _ = tx.send(GitEvent::Notice {
                            message: action_label.to_string(),
                            is_error: false,
                        });
                        if !file_path.trim().is_empty() {
                            if let Ok(updated_diff) = compute_file_diff(&root, &file_path, staged) {
                                let _ = tx.send(GitEvent::DiffLoaded {
                                    cwd: cwd.clone(),
                                    title: file_path.clone(),
                                    file_path: Some(file_path),
                                    diff: updated_diff,
                                    staged,
                                });
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(GitEvent::Notice {
                            message: format!("Hunk apply failed: {e}"),
                            is_error: true,
                        });
                    }
                }
            }
            refresh_cwd = Some(cwd);
        }
        GitRequest::ScanFleetCollisions { cwds } => {
            let report = scan_fleet_collisions(&cwds);
            let _ = tx.send(GitEvent::CollisionsUpdated(report));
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
    let root = match get_repo_root_result(cwd) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Some((
                GitStatus {
                    branch: "no-repo".to_string(),
                    clean: true,
                    ..Default::default()
                },
                Vec::new(),
                Vec::new(),
            ));
        }
        Err(_) => return None,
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
        let line = line.strip_suffix('\r').unwrap_or(line);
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
                let (raw_dest, _raw_orig) = parts[9].split_once('\t').unwrap_or((parts[9], ""));
                let dest = unquote_git_path(raw_dest);
                if xy.first().copied().unwrap_or(b'.') != b'.' {
                    let c = xy[0] as char;
                    staged.push(GitFileStatus {
                        path: dest.clone(),
                        status: c.to_string(),
                        status_text: status_label(c),
                        staged: true,
                    });
                }
                if xy.get(1).copied().unwrap_or(b'.') != b'.' {
                    let c = xy[1] as char;
                    unstaged.push(GitFileStatus {
                        path: dest,
                        status: c.to_string(),
                        status_text: status_label(c),
                        staged: false,
                    });
                }
            }
        } else if let Some(rest) = line.strip_prefix("? ") {
            untracked.push(GitFileStatus {
                path: unquote_git_path(rest),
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
    let s = raw.strip_suffix('\r').unwrap_or(raw);
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        let inner = &bytes[1..bytes.len() - 1];
        let mut out = Vec::with_capacity(inner.len());
        let mut i = 0;
        while i < inner.len() {
            if inner[i] == b'\\' && i + 1 < inner.len() {
                i += 1;
                match inner[i] {
                    b'\\' => out.push(b'\\'),
                    b'"' => out.push(b'"'),
                    b'a' => out.push(0x07),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0c),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'v' => out.push(0x0b),
                    b0 @ b'0'..=b'7' => {
                        let mut val = b0 - b'0';
                        if i + 1 < inner.len() && (b'0'..=b'7').contains(&inner[i + 1]) {
                            i += 1;
                            val = val.wrapping_mul(8).wrapping_add(inner[i] - b'0');
                            if i + 1 < inner.len() && (b'0'..=b'7').contains(&inner[i + 1]) {
                                i += 1;
                                val = val.wrapping_mul(8).wrapping_add(inner[i] - b'0');
                            }
                        }
                        out.push(val);
                    }
                    other => {
                        out.push(b'\\');
                        out.push(other);
                    }
                }
                i += 1;
            } else {
                out.push(inner[i]);
                i += 1;
            }
        }
        String::from_utf8(out)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    } else {
        s.to_string()
    }
}

fn status_label(c: char) -> String {
    match c {
        'M' => "Modified",
        'A' => "Added",
        'D' => "Deleted",
        'R' => "Renamed",
        'C' => "Copied",
        'T' => "Typechange",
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

fn parse_worktrees(root: &str) -> Vec<GitWorktreeInfo> {
    let Ok(out) = run_git_opts(root, true, &["worktree", "list", "--porcelain"]) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut cur: Option<GitWorktreeInfo> = None;

    for line in out.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if let Some(wt) = cur.take() {
                items.push(wt);
            }
            continue;
        }
        if let Some(path) = line.strip_prefix("worktree ") {
            if let Some(prev) = cur.take() {
                items.push(prev);
            }
            cur = Some(GitWorktreeInfo {
                path: path.to_string(),
                branch: String::new(),
                head: String::new(),
                is_main: items.is_empty(),
                is_bare: false,
                prunable: false,
            });
        } else if let Some(ref mut wt) = cur {
            if let Some(head) = line.strip_prefix("HEAD ") {
                wt.head = head.trim().to_string();
            } else if let Some(br) = line.strip_prefix("branch ") {
                let raw_br = br.trim();
                wt.branch = raw_br
                    .strip_prefix("refs/heads/")
                    .unwrap_or(raw_br)
                    .to_string();
            } else if line == "detached" {
                wt.branch = "(detached)".to_string();
            } else if line == "bare" {
                wt.is_bare = true;
                if wt.branch.is_empty() {
                    wt.branch = "(bare)".to_string();
                }
            } else if line == "prunable" || line.starts_with("prunable ") {
                wt.prunable = true;
            }
        }
    }
    if let Some(wt) = cur.take() {
        items.push(wt);
    }
    items
}

fn resolve_main_worktree_root(base_cwd: &str) -> Result<String, String> {
    if !Path::new(base_cwd).is_dir() {
        return Err("Selected directory does not exist".to_string());
    }
    let repo_top = get_repo_root_result(base_cwd)?
        .ok_or_else(|| "Selected folder is not inside a Git repository".to_string())?;

    let git_dir = run_git_opts(base_cwd, true, &["rev-parse", "--path-format=absolute", "--git-dir"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let common_git = run_git_opts(
        base_cwd,
        true,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty());

    if let (Some(gd), Some(cg)) = (git_dir, common_git.as_ref()) {
        if normalize_key(&gd) == normalize_key(cg) {
            return Ok(repo_top);
        }
    }

    if let Some(first) = parse_worktrees(base_cwd)
        .into_iter()
        .find(|w| w.is_main && !w.is_bare)
    {
        if run_git_opts(&first.path, true, &["rev-parse", "--is-inside-work-tree"])
            .ok()
            .as_deref()
            .map(str::trim)
            == Some("true")
        {
            return Ok(first.path);
        }
    }

    if let Some(cg) = common_git {
        let cfg_path = Path::new(&cg).join("config");
        let cfg_str = cfg_path.to_string_lossy().to_string();
        if let Some(core_wt) = run_git_opts(
            base_cwd,
            true,
            &["config", "--file", &cfg_str, "--get", "core.worktree"],
        )
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        {
            let resolved = Path::new(&cg).join(core_wt);
            if let Ok(canon) = resolved.canonicalize() {
                let mut s = canon.to_string_lossy().to_string();
                if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
                    s = format!(r"\\{stripped}");
                } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
                    s = stripped.to_string();
                }
                if run_git_opts(&s, true, &["rev-parse", "--is-inside-work-tree"])
                    .ok()
                    .as_deref()
                    .map(str::trim)
                    == Some("true")
                {
                    return Ok(s);
                }
            }
        }
    }

    Ok(repo_top)
}

/// Resolves the main repository root (even if `base_cwd` is already inside a linked worktree or submodule!)
/// so worktrees never nest recursively (`<wt>-worktrees-worktrees`) or write inside `.git/modules/`.
pub fn provision_git_worktree_from(
    base_cwd: &str,
    slug: &str,
    base_ref: Option<&str>,
) -> Result<(String, String), String> {
    let main_root = resolve_main_worktree_root(base_cwd)?;
    let resolved_ref = match base_ref.map(str::trim).filter(|s| !s.is_empty()) {
        None => "HEAD".to_string(),
        Some(r) if r == "HEAD" => "HEAD".to_string(),
        Some(r) if is_safe_branch_name(r) || is_valid_git_oid(r) => r.to_string(),
        Some(bad) => return Err(format!("Rejected unsafe base ref '{bad}'")),
    };

    if resolved_ref == "HEAD" {
        if is_unborn_head(&main_root) {
            return Err(
                "Repository has no commits yet (unborn HEAD) — create an initial commit before isolating a worktree"
                    .to_string(),
            );
        }
    } else {
        let commit_spec = format!("{resolved_ref}^{{commit}}");
        if run_git_opts(
            &main_root,
            true,
            &["rev-parse", "--verify", "--quiet", "--end-of-options", &commit_spec],
        )
        .is_err()
        {
            return Err(format!(
                "Base ref '{resolved_ref}' was not found in repository"
            ));
        }
    }

    let root_path = Path::new(&main_root);
    let repo_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "repo".to_string());
    let parent = root_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "Cannot create sibling worktree directory for filesystem root".to_string())?;

    let mut safe_slug = sanitize_slug(slug);
    if safe_slug.len() > 24 {
        safe_slug.truncate(24);
        safe_slug = safe_slug.trim_end_matches('-').to_string();
    }
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..6];
    let branch_slug = format!("{safe_slug}-{suffix}");
    let branch_name = format!("aqro/{branch_slug}");

    let wt_base = parent.join(format!("{repo_name}-wt"));
    let wt_base_existed = wt_base.exists();
    fs::create_dir_all(&wt_base)
        .map_err(|e| format!("Failed creating worktrees directory: {e}"))?;

    let wt_target = wt_base.join(&branch_slug);
    let wt_str = wt_target.to_string_lossy().to_string();

    if let Err(e) = run_git(
        &main_root,
        &[
            "worktree",
            "add",
            "-b",
            &branch_name,
            "--",
            &wt_str,
            &resolved_ref,
        ],
    ) {
        if !wt_base_existed {
            let _ = fs::remove_dir(&wt_base);
        }
        return Err(format!("git worktree add failed: {e}"));
    }

    Ok((wt_str, branch_name))
}

/// Thin wrapper provisioning a worktree from current `HEAD`.
#[allow(dead_code)]
pub fn provision_git_worktree(base_cwd: &str, raw_slug: &str) -> Result<(String, String), String> {
    provision_git_worktree_from(base_cwd, raw_slug, None)
}

fn parse_merge_tree_conflicts(stdout: &str) -> HashSet<String> {
    let mut conflicts = HashSet::new();
    let mut in_stage_section = false;
    for (idx, raw_line) in stdout.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if idx == 0 && is_valid_git_oid(line.trim()) {
            in_stage_section = true;
            continue;
        }
        if line.is_empty() {
            in_stage_section = false;
            continue;
        }
        if in_stage_section {
            if let Some((_meta, raw_path)) = line.split_once('\t') {
                let p = unquote_git_path(raw_path).replace('\\', "/");
                if !p.is_empty() {
                    conflicts.insert(p);
                }
            }
        } else if line.starts_with("CONFLICT (") {
            if let Some(pos) = line.rfind(" in ") {
                let p = line[pos + 4..].trim().replace('\\', "/");
                if !p.is_empty() {
                    conflicts.insert(p);
                }
            }
        }
    }
    conflicts
}

fn collect_dirty_paths(root: &str) -> HashSet<String> {
    let mut dirty = HashSet::new();
    if let Some(st) = parse_status(root) {
        for f in st
            .staged
            .into_iter()
            .chain(st.unstaged.into_iter())
            .chain(st.untracked.into_iter())
        {
            let clean = f.path.replace('\\', "/").trim_end_matches('/').to_string();
            if !clean.is_empty() {
                dirty.insert(clean);
            }
        }
    }
    dirty
}

fn collect_committed_paths_since(root: &str, base_oid: &str, head_oid: &str) -> HashSet<String> {
    let mut files = HashSet::new();
    let range = format!("{base_oid}..{head_oid}");
    if let Ok(out) = run_git_opts(root, true, &["diff", "--name-only", "-z", "--end-of-options", &range]) {
        for entry in out.split('\0') {
            let p = entry.trim().replace('\\', "/");
            if !p.is_empty() {
                files.insert(p);
            }
        }
    }
    files
}

/// Scans active CWDs grouped by `--git-common-dir` for shared CWDs, cross-worktree file overlaps,
/// and `git merge-tree --write-tree` textual merge conflicts.
pub fn scan_fleet_collisions(cwds: &[String]) -> CollisionReport {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut unique_cwds: Vec<(String, String)> = Vec::new();
    for raw in cwds {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = normalize_key(trimmed);
        let c = counts.entry(key.clone()).or_insert(0);
        *c += 1;
        if *c == 1 {
            unique_cwds.push((key, trimmed.to_string()));
        }
    }

    let shared_cwds: HashMap<String, usize> =
        counts.into_iter().filter(|(_, cnt)| *cnt > 1).collect();

    struct RepoGroup {
        sample_dir: String,
        input_cwd_to_wt_top: Vec<(String, String)>,
    }

    let mut groups: HashMap<String, RepoGroup> = HashMap::new();
    for (cwd_key, raw_cwd) in &unique_cwds {
        if !Path::new(raw_cwd).is_dir() {
            continue;
        }
        let Ok(common_raw) = run_git_opts(
            raw_cwd,
            true,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        ) else {
            continue;
        };
        let common_trimmed = common_raw.trim();
        if common_trimmed.is_empty() {
            continue;
        }
        let Some(wt_top) = get_repo_root(raw_cwd) else {
            continue;
        };
        let common_key = normalize_key(common_trimmed);
        let wt_top_key = normalize_key(&wt_top);
        let group = groups.entry(common_key).or_insert_with(|| RepoGroup {
            sample_dir: wt_top.clone(),
            input_cwd_to_wt_top: Vec::new(),
        });
        group.input_cwd_to_wt_top.push((cwd_key.clone(), wt_top_key));
    }

    struct ScannedWt {
        key: String,
        path: String,
        branch: String,
        head_oid: Option<String>,
        dirty_files: HashSet<String>,
    }

    let mut collisions_by_cwd: HashMap<String, Vec<FileCollision>> = HashMap::new();

    for group in groups.into_values() {
        let mut wt_map: HashMap<String, ScannedWt> = HashMap::new();
        for wt in parse_worktrees(&group.sample_dir) {
            if wt.is_bare || wt.prunable || !Path::new(&wt.path).is_dir() {
                continue;
            }
            let key = normalize_key(&wt.path);
            let head_oid = if !wt.head.is_empty() && is_valid_git_oid(&wt.head) {
                Some(wt.head.clone())
            } else {
                run_git_opts(&wt.path, true, &["rev-parse", "--verify", "--quiet", "HEAD"])
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| is_valid_git_oid(s))
            };
            let branch = if wt.branch.is_empty() {
                run_git_opts(&wt.path, true, &["rev-parse", "--abbrev-ref", "HEAD"])
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "(detached)".to_string())
            } else {
                wt.branch
            };
            let dirty_files = collect_dirty_paths(&wt.path);
            wt_map.insert(
                key.clone(),
                ScannedWt {
                    key,
                    path: wt.path,
                    branch,
                    head_oid,
                    dirty_files,
                },
            );
        }

        // Ensure every input worktree root in this repo group is represented even if worktree list skipped it
        for (cwd_key, wt_top_key) in &group.input_cwd_to_wt_top {
            if !wt_map.contains_key(wt_top_key) {
                if let Some(raw_match) = unique_cwds
                    .iter()
                    .find(|(ck, _)| ck == cwd_key)
                    .map(|(_, r)| r)
                {
                    if let Some(root) = get_repo_root(raw_match) {
                        let key = normalize_key(&root);
                        let head_oid =
                            run_git_opts(&root, true, &["rev-parse", "--verify", "--quiet", "HEAD"])
                                .ok()
                                .map(|s| s.trim().to_string())
                                .filter(|s| is_valid_git_oid(s));
                        let branch = run_git_opts(&root, true, &["rev-parse", "--abbrev-ref", "HEAD"])
                            .ok()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "(detached)".to_string());
                        let dirty_files = collect_dirty_paths(&root);
                        wt_map.insert(
                            key.clone(),
                            ScannedWt {
                                key,
                                path: root,
                                branch,
                                head_oid,
                                dirty_files,
                            },
                        );
                    }
                }
            }
        }

        let entries: Vec<ScannedWt> = wt_map.into_values().collect();
        if entries.len() < 2 {
            continue;
        }

        let mut per_wt_files: Vec<HashMap<String, FileCollision>> =
            vec![HashMap::new(); entries.len()];

        for i in 0..entries.len() {
            for j in (i + 1)..entries.len() {
                let (committed_i, committed_j) = match (&entries[i].head_oid, &entries[j].head_oid) {
                    (Some(hi), Some(hj)) if hi != hj => {
                        if let Ok(mb_raw) = run_git_opts(
                            &entries[i].path,
                            true,
                            &["merge-base", "--end-of-options", hi, hj],
                        ) {
                            let mb = mb_raw.trim();
                            if is_valid_git_oid(mb) {
                                (
                                    collect_committed_paths_since(&entries[i].path, mb, hi),
                                    collect_committed_paths_since(&entries[j].path, mb, hj),
                                )
                            } else {
                                (HashSet::new(), HashSet::new())
                            }
                        } else {
                            (HashSet::new(), HashSet::new())
                        }
                    }
                    _ => (HashSet::new(), HashSet::new()),
                };

                let touched_i: HashSet<&String> = entries[i]
                    .dirty_files
                    .iter()
                    .chain(committed_i.iter())
                    .collect();
                let touched_j: HashSet<&String> = entries[j]
                    .dirty_files
                    .iter()
                    .chain(committed_j.iter())
                    .collect();

                let overlap: Vec<String> = touched_i
                    .intersection(&touched_j)
                    .map(|s| (*s).clone())
                    .collect();

                if overlap.is_empty() {
                    continue;
                }

                let conflicted_paths = match (&entries[i].head_oid, &entries[j].head_oid) {
                    (Some(hi), Some(hj)) if hi != hj => {
                        match run_git_raw(
                            &entries[i].path,
                            true,
                            &["merge-tree", "--write-tree", hi, hj],
                        ) {
                            Ok((1, stdout, _)) => parse_merge_tree_conflicts(&stdout),
                            _ => HashSet::new(),
                        }
                    }
                    _ => HashSet::new(),
                };

                let peer_for_i = CollisionPeer {
                    branch: entries[j].branch.clone(),
                    cwd: entries[j].path.clone(),
                    agent_label: entries[j].branch.clone(),
                };
                let peer_for_j = CollisionPeer {
                    branch: entries[i].branch.clone(),
                    cwd: entries[i].path.clone(),
                    agent_label: entries[i].branch.clone(),
                };

                for rel in overlap {
                    let is_conf = conflicted_paths.contains(&rel);

                    let ent_i = per_wt_files[i].entry(rel.clone()).or_insert_with(|| FileCollision {
                        rel_path: rel.clone(),
                        has_conflict: false,
                        peers: Vec::new(),
                    });
                    ent_i.has_conflict |= is_conf;
                    if !ent_i.peers.iter().any(|p| normalize_key(&p.cwd) == entries[j].key) {
                        ent_i.peers.push(peer_for_i.clone());
                    }

                    let ent_j = per_wt_files[j].entry(rel.clone()).or_insert_with(|| FileCollision {
                        rel_path: rel,
                        has_conflict: false,
                        peers: Vec::new(),
                    });
                    ent_j.has_conflict |= is_conf;
                    if !ent_j.peers.iter().any(|p| normalize_key(&p.cwd) == entries[i].key) {
                        ent_j.peers.push(peer_for_j.clone());
                    }
                }
            }
        }

        let mut wt_lists: HashMap<String, Vec<FileCollision>> = HashMap::new();
        for (wt, wt_files) in entries.into_iter().zip(per_wt_files) {
            let mut list: Vec<FileCollision> = wt_files.into_values().collect();
            list.sort_by(|a, b| {
                b.has_conflict
                    .cmp(&a.has_conflict)
                    .then_with(|| a.rel_path.cmp(&b.rel_path))
            });
            if !list.is_empty() {
                wt_lists.insert(wt.key.clone(), list.clone());
                collisions_by_cwd.insert(wt.key, list);
            }
        }

        for (cwd_key, wt_top_key) in group.input_cwd_to_wt_top {
            if let Some(list) = wt_lists.get(&wt_top_key) {
                collisions_by_cwd.insert(cwd_key, list.clone());
            }
        }
    }

    CollisionReport {
        collisions_by_cwd,
        shared_cwds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_temp_dir(label: &str) -> TempDirGuard {
        let dir = std::env::temp_dir().join(format!(
            "aqro_git_test_{}_{}",
            label,
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        TempDirGuard(dir)
    }

    fn init_temp_repo(dir: &Path) -> String {
        let root = dir.to_string_lossy().to_string();
        run_git(&root, &["init", "-b", "main"]).expect("git init");
        run_git(&root, &["config", "user.name", "Aqro Test"]).expect("git user.name");
        run_git(&root, &["config", "user.email", "test@aqro.local"]).expect("git user.email");
        fs::write(dir.join("shared.txt"), "line1\nline2\nline3\n").expect("write shared.txt");
        run_git(&root, &["add", "shared.txt"]).expect("git add");
        run_git(&root, &["commit", "-m", "initial commit"]).expect("git commit");
        root
    }

    #[test]
    fn test_build_partial_hunk_patch_forward_and_reverse() {
        let file_hdr = "diff --git a/src/demo.rs b/src/demo.rs\nindex 111..222 100644\n--- a/src/demo.rs\n+++ b/src/demo.rs";
        let hunk_hdr = "@@ -10,4 +10,5 @@ fn demo() {";
        let raw_lines = vec![
            " let a = 1;".to_string(),
            "-let b = 2;".to_string(),
            "+let b = 20;".to_string(),
            "+let c = 30;".to_string(),
        ];

        let forward =
            build_partial_hunk_patch(file_hdr, hunk_hdr, &raw_lines, false).expect("forward patch");
        assert!(forward.starts_with("--- a/src/demo.rs\n+++ b/src/demo.rs\n"));
        assert!(forward.contains("@@ -10,2 +10,3 @@ fn demo() {\n"));
        assert!(forward.contains("\n-let b = 2;\n+let b = 20;\n+let c = 30;\n"));

        let reversed =
            build_partial_hunk_patch(file_hdr, hunk_hdr, &raw_lines, true).expect("reverse patch");
        assert!(reversed.starts_with("--- a/src/demo.rs\n+++ b/src/demo.rs\n"));
        assert!(reversed.contains("@@ -10,3 +10,2 @@ fn demo() {\n"));
        assert!(reversed.contains("\n+let b = 2;\n-let b = 20;\n-let c = 30;\n"));
    }

    #[test]
    fn test_partial_hunk_apply_in_temp_repo() {
        let tmp = make_temp_dir("hunk_apply");
        let repo_dir = tmp.0.join("repo");
        fs::create_dir_all(&repo_dir).unwrap();
        let root = init_temp_repo(&repo_dir);

        // Modify shared.txt and stage only a constructed zero-context hunk
        fs::write(repo_dir.join("shared.txt"), "line1\nline2-edited\nline3\n").unwrap();
        let patch = build_partial_hunk_patch(
            "--- a/shared.txt\n+++ b/shared.txt",
            "@@ -2,1 +2,1 @@",
            &["-line2".to_string(), "+line2-edited".to_string()],
            false,
        )
        .unwrap();

        run_git_stdin(&root, &["apply", "--unidiff-zero", "--cached", "-"], patch.as_bytes())
            .expect("stage hunk");
        let staged_diff = run_git_opts(&root, true, &["diff", "--cached"]).unwrap();
        assert!(staged_diff.contains("+line2-edited"));

        // Reverse-unstage via -R on the same forward patch
        run_git_stdin(
            &root,
            &["apply", "--unidiff-zero", "--cached", "-R", "-"],
            patch.as_bytes(),
        )
        .expect("unstage hunk");
        let staged_after = run_git_opts(&root, true, &["diff", "--cached"]).unwrap();
        assert!(staged_after.trim().is_empty());
    }

    #[test]
    fn test_scan_fleet_collisions_and_worktree_base_ref() {
        let tmp = make_temp_dir("collisions");
        let repo_dir = tmp.0.join("repo");
        fs::create_dir_all(&repo_dir).unwrap();
        let root = init_temp_repo(&repo_dir);

        assert!(provision_git_worktree_from(&root, "bad", Some("--upload-pack=evil")).is_err());

        let (wt_a, _br_a) =
            provision_git_worktree_from(&root, "alpha", Some("main")).expect("provision wt_a");
        let (wt_b, _br_b) =
            provision_git_worktree_from(&root, "beta", Some("main")).expect("provision wt_b");

        fs::write(Path::new(&wt_a).join("shared.txt"), "line1\nalpha_edit\nline3\n").unwrap();
        run_git(&wt_a, &["commit", "-am", "alpha edit"]).unwrap();

        fs::write(Path::new(&wt_b).join("shared.txt"), "line1\nbeta_edit\nline3\n").unwrap();
        run_git(&wt_b, &["commit", "-am", "beta edit"]).unwrap();

        let report = scan_fleet_collisions(&[wt_a.clone(), wt_b.clone(), wt_a.clone()]);
        assert_eq!(report.shared_cwds.get(&normalize_key(&wt_a)), Some(&2));

        let cols_a = report
            .collisions_by_cwd
            .get(&normalize_key(&wt_a))
            .expect("collisions for wt_a");
        assert!(cols_a.iter().any(|c| c.rel_path == "shared.txt"));
        let shared_col = cols_a.iter().find(|c| c.rel_path == "shared.txt").unwrap();
        assert!(!shared_col.peers.is_empty());
        // Git >= 2.38 flags merge-tree conflict on the exact same edited line
        let has_modern_merge_tree = run_git_raw(&wt_a, true, &["merge-tree", "--write-tree", "HEAD", "HEAD"])
            .map(|(code, _, _)| code == 0)
            .unwrap_or(false);
        if has_modern_merge_tree {
            assert!(shared_col.has_conflict);
        }
    }
}
