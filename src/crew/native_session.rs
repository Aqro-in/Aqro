//! F2: `NativeSessionRef`, per-agent session resolvers, and background session discovery.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::crew::identity::claude_launch_args_with_name;
use crate::managers::projects::normalize_key;
use crate::managers::session_store::resolve_native_resume_args;
use crate::types::{AgentType, PaneState};

pub use crate::types::NativeSessionRef;

/// Maximum length for non-UUID native session identifiers (S18).
pub const MAX_NATIVE_SESSION_ID_LEN: usize = 128;

/// Background discovery probe offsets after pane spawn (+5s, +20s, +60s).
pub const DISCOVERY_DELAYS: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(20),
    Duration::from_secs(60),
];

/// Non-secret store-path overrides captured from a pane's scoped spawn environment
/// so background discovery inspects the same isolated profile store as the child CLI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoverEnvPaths {
    pub home_dir: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    pub hermes_home: Option<PathBuf>,
}

impl DiscoverEnvPaths {
    /// Extracts only store-path variables from `env` (case-insensitive on keys; never copies secrets).
    pub fn from_env(env: &HashMap<String, String>) -> Self {
        let get = |key: &str| -> Option<PathBuf> {
            env.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.trim())
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Self {
            home_dir: get("HOME")
                .or_else(|| get("USERPROFILE"))
                .or_else(dirs::home_dir),
            local_app_data: get("LOCALAPPDATA").or_else(dirs::data_local_dir),
            xdg_data_home: get("XDG_DATA_HOME"),
            codex_home: get("CODEX_HOME"),
            hermes_home: get("HERMES_HOME"),
        }
    }
}

/// Context passed to background post-spawn session discovery (Step 2.2).
#[derive(Debug, Clone)]
pub struct DiscoverCtx {
    pub pane_id: String,
    pub agent: AgentType,
    pub cwd: String,
    pub profile_id: Option<String>,
    pub spawn_at: i64,
    pub spawn_at_ms: i64,
    pub env_paths: DiscoverEnvPaths,
}

impl DiscoverCtx {
    fn effective_spawn_ms(&self) -> i64 {
        if self.spawn_at_ms > 0 {
            self.spawn_at_ms
        } else {
            self.spawn_at.saturating_mul(1000)
        }
    }

    fn effective_spawn_secs(&self) -> i64 {
        if self.spawn_at > 0 {
            self.spawn_at
        } else if self.spawn_at_ms > 0 {
            self.spawn_at_ms / 1000
        } else {
            0
        }
    }
}

/// Per-agent strategy for pre-assigning, discovering, and resuming native CLI conversations.
pub trait NativeSessionResolver: Send + Sync {
    /// Extra CLI args for a new session plus the pinned `NativeSessionRef`, if pre-assignable.
    fn pre_assign(
        &self,
        user_args: &[String],
        profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)>;

    /// Background discovery after spawn (runs strictly off the UI thread).
    fn discover(&self, _ctx: &DiscoverCtx) -> Option<NativeSessionRef> {
        None
    }

    /// CLI args to resume an existing native session.
    fn resume_args(&self, r: &NativeSessionRef) -> Vec<String>;
}

/// Validates a native session ID against S18 (strict canonical UUID for Claude; `[A-Za-z0-9._-]{1,128}` otherwise).
pub fn is_valid_native_session_id(agent: AgentType, id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_NATIVE_SESSION_ID_LEN {
        return false;
    }
    if agent == AgentType::Claude {
        return id.len() == 36
            && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
            && uuid::Uuid::parse_str(id).is_ok();
    }
    if id == "." || id == ".." || id.starts_with('-') {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Returns `true` if `agent` uses post-spawn background session discovery (Codex, Agy, Hermes, OpenCode).
pub fn agent_supports_discovery(agent: AgentType) -> bool {
    matches!(
        agent,
        AgentType::Codex | AgentType::Agy | AgentType::Hermes | AgentType::OpenCode
    )
}

fn open_readonly_db(path: &Path) -> Option<rusqlite::Connection> {
    if !path.is_file() {
        return None;
    }
    let flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = rusqlite::Connection::open_with_flags(path, flags).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(250));
    Some(conn)
}

fn target_cwd_keys(cwd: &str) -> (String, Option<String>) {
    let raw = normalize_key(cwd);
    let canon = fs::canonicalize(cwd)
        .ok()
        .map(|p| normalize_key(&p.to_string_lossy()))
        .filter(|k| k != &raw);
    (raw, canon)
}

fn cwds_match(candidate_raw: &str, target_raw: &str, target_canon: Option<&str>) -> bool {
    let cand_raw = normalize_key(candidate_raw);
    if cand_raw == target_raw {
        return true;
    }
    if let Some(t_canon) = target_canon {
        if cand_raw == t_canon {
            return true;
        }
        if let Ok(c_canon) = fs::canonicalize(candidate_raw) {
            return normalize_key(&c_canon.to_string_lossy()) == t_canon;
        }
    } else if let Ok(c_canon) = fs::canonicalize(candidate_raw) {
        return normalize_key(&c_canon.to_string_lossy()) == target_raw;
    }
    false
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn file_uri_to_path(raw_uri: &str) -> Option<String> {
    let trimmed = raw_uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("file://") {
        let after_scheme = &trimmed[7..];
        let decoded = percent_decode(after_scheme);
        let rest = if decoded
            .get(..10)
            .is_some_and(|p| p.eq_ignore_ascii_case("localhost/"))
        {
            &decoded[9..]
        } else {
            decoded.as_str()
        };
        if let Some(after_slash) = rest.strip_prefix('/') {
            let b = after_slash.as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                return Some(after_slash.to_string());
            }
            return Some(rest.to_string());
        }
        return Some(format!("//{rest}"));
    }
    Some(trimmed.to_string())
}

fn parse_timestamp_ms(val: rusqlite::types::ValueRef<'_>) -> Option<i64> {
    match val {
        rusqlite::types::ValueRef::Integer(n) => {
            if n.abs() >= 1_000_000_000_000 {
                Some(n)
            } else {
                Some(n.saturating_mul(1000))
            }
        }
        rusqlite::types::ValueRef::Real(f) => {
            if !f.is_finite() {
                return None;
            }
            if f.abs() >= 1_000_000_000_000.0 {
                Some(f.round() as i64)
            } else {
                Some((f * 1000.0).round() as i64)
            }
        }
        rusqlite::types::ValueRef::Text(bytes) => {
            let raw = std::str::from_utf8(bytes).ok()?.trim();
            if raw.is_empty() {
                return None;
            }
            let mut norm = raw.to_string();
            if norm.len() > 10 && norm.as_bytes()[10] == b' ' {
                norm.replace_range(10..11, "T");
            }
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&norm) {
                return Some(dt.timestamp_millis());
            }
            if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(&norm, "%Y-%m-%dT%H:%M:%S%.f") {
                return Some(ndt.and_utc().timestamp_millis());
            }
            if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(&norm, "%Y-%m-%dT%H:%M:%S") {
                return Some(ndt.and_utc().timestamp_millis());
            }
            None
        }
        _ => None,
    }
}

fn finalize_unique_candidate(
    agent: AgentType,
    candidates: Vec<String>,
    profile_id: Option<&str>,
) -> Option<NativeSessionRef> {
    if candidates.len() != 1 {
        return None;
    }
    let id = candidates.into_iter().next()?;
    if !is_valid_native_session_id(agent, &id) {
        return None;
    }
    Some(NativeSessionRef {
        id,
        exact: true,
        profile_id: profile_id.map(str::to_string),
        captured_at: chrono::Utc::now().timestamp(),
    })
}

/// Returns `true` if user/profile args already specify `--resume`, `-r`, `--continue`, `-c`, or `--session-id`.
pub fn claude_has_session_flag(args: &[String]) -> bool {
    args.iter().any(|a| {
        a == "--resume"
            || a.starts_with("--resume=")
            || a == "-r"
            || a.starts_with("-r=")
            || a == "--continue"
            || a.starts_with("--continue=")
            || a == "-c"
            || a.starts_with("-c=")
            || a == "--session-id"
            || a.starts_with("--session-id=")
    })
}

/// Session resolver for Claude Code (`--session-id <uuid>` on fresh spawn, `--resume <uuid>` on wake).
#[derive(Debug, Default, Clone, Copy)]
pub struct ClaudeSessionResolver;

impl NativeSessionResolver for ClaudeSessionResolver {
    fn pre_assign(
        &self,
        user_args: &[String],
        profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)> {
        if claude_has_session_flag(user_args) {
            return None;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let native = NativeSessionRef {
            id: id.clone(),
            exact: true,
            profile_id: profile_id.map(str::to_string),
            captured_at: chrono::Utc::now().timestamp(),
        };
        Some((vec!["--session-id".to_string(), id], native))
    }

    fn resume_args(&self, r: &NativeSessionRef) -> Vec<String> {
        if !is_valid_native_session_id(AgentType::Claude, &r.id) {
            return Vec::new();
        }
        vec!["--resume".to_string(), r.id.clone()]
    }
}

/// Session resolver for Codex CLI (`$CODEX_HOME/state_5.sqlite`, `resume <id>`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CodexSessionResolver;

impl CodexSessionResolver {
    fn db_path(env: &DiscoverEnvPaths) -> Option<PathBuf> {
        let base = env
            .codex_home
            .clone()
            .or_else(|| env.home_dir.as_ref().map(|h| h.join(".codex")))?;
        Some(base.join("state_5.sqlite"))
    }
}

impl NativeSessionResolver for CodexSessionResolver {
    fn pre_assign(
        &self,
        _user_args: &[String],
        _profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)> {
        None
    }

    fn discover(&self, ctx: &DiscoverCtx) -> Option<NativeSessionRef> {
        let db_path = Self::db_path(&ctx.env_paths)?;
        let conn = open_readonly_db(&db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT id, cwd, created_at_ms FROM threads WHERE archived = 0 ORDER BY created_at_ms DESC LIMIT 20",
            )
            .ok()?;

        let spawn_ms = ctx.effective_spawn_ms();
        let (target_raw, target_canon) = target_cwd_keys(&ctx.cwd);
        let rows = stmt
            .query_map([], |row| {
                let id: Option<String> = row.get(0)?;
                let cwd: Option<String> = row.get(1)?;
                let created_at_ms: Option<i64> = row.get(2)?;
                Ok((id, cwd, created_at_ms))
            })
            .ok()?;

        let mut candidates = Vec::new();
        for row in rows.flatten() {
            let (Some(id), Some(cwd), Some(created_at_ms)) = row else {
                continue;
            };
            if id.is_empty() || created_at_ms < spawn_ms {
                continue;
            }
            if cwds_match(&cwd, &target_raw, target_canon.as_deref()) {
                candidates.push(id);
                if candidates.len() > 1 {
                    return None;
                }
            }
        }
        finalize_unique_candidate(AgentType::Codex, candidates, ctx.profile_id.as_deref())
    }

    fn resume_args(&self, r: &NativeSessionRef) -> Vec<String> {
        if !is_valid_native_session_id(AgentType::Codex, &r.id) {
            return Vec::new();
        }
        vec!["resume".to_string(), r.id.clone()]
    }
}

/// Session resolver for Antigravity CLI (`<HOME>/.gemini/antigravity-cli/conversation_summaries.db`, `--conversation <id>`).
#[derive(Debug, Default, Clone, Copy)]
pub struct AgySessionResolver;

impl AgySessionResolver {
    fn db_path(env: &DiscoverEnvPaths) -> Option<PathBuf> {
        let home = env.home_dir.as_ref()?;
        Some(
            home.join(".gemini")
                .join("antigravity-cli")
                .join("conversation_summaries.db"),
        )
    }

    fn workspace_uris_match(raw: &str, target_raw: &str, target_canon: Option<&str>) -> bool {
        if let Ok(uris) = serde_json::from_str::<Vec<String>>(raw) {
            return uris.iter().any(|u| {
                file_uri_to_path(u)
                    .is_some_and(|p| cwds_match(&p, target_raw, target_canon))
            });
        }
        file_uri_to_path(raw).is_some_and(|p| cwds_match(&p, target_raw, target_canon))
    }
}

impl NativeSessionResolver for AgySessionResolver {
    fn pre_assign(
        &self,
        _user_args: &[String],
        _profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)> {
        None
    }

    fn discover(&self, ctx: &DiscoverCtx) -> Option<NativeSessionRef> {
        let db_path = Self::db_path(&ctx.env_paths)?;
        let conn = open_readonly_db(&db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT conversation_id, workspace_uris, last_modified_time FROM conversation_summaries ORDER BY last_modified_time DESC LIMIT 20",
            )
            .ok()?;

        let spawn_ms = ctx.effective_spawn_ms();
        let (target_raw, target_canon) = target_cwd_keys(&ctx.cwd);
        let rows = stmt
            .query_map([], |row| {
                let id: Option<String> = row.get(0)?;
                let workspace_uris: Option<String> = row.get(1)?;
                let modified_ms = parse_timestamp_ms(row.get_ref(2)?);
                Ok((id, workspace_uris, modified_ms))
            })
            .ok()?;

        let mut candidates = Vec::new();
        for row in rows.flatten() {
            let (Some(id), Some(uris), Some(modified_ms)) = row else {
                continue;
            };
            if id.is_empty() || modified_ms < spawn_ms {
                continue;
            }
            if Self::workspace_uris_match(&uris, &target_raw, target_canon.as_deref()) {
                candidates.push(id);
                if candidates.len() > 1 {
                    return None;
                }
            }
        }
        finalize_unique_candidate(AgentType::Agy, candidates, ctx.profile_id.as_deref())
    }

    fn resume_args(&self, r: &NativeSessionRef) -> Vec<String> {
        if !is_valid_native_session_id(AgentType::Agy, &r.id) {
            return Vec::new();
        }
        vec!["--conversation".to_string(), r.id.clone()]
    }
}

/// Session resolver for Hermes CLI (`$HERMES_HOME/state.db` or `$LOCALAPPDATA/hermes/state.db`, `--resume <id>`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HermesSessionResolver;

impl HermesSessionResolver {
    fn db_path(env: &DiscoverEnvPaths) -> Option<PathBuf> {
        if let Some(ref hh) = env.hermes_home {
            return Some(hh.join("state.db"));
        }
        #[cfg(target_os = "windows")]
        {
            env.local_app_data
                .as_ref()
                .map(|la| la.join("hermes").join("state.db"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            env.home_dir
                .as_ref()
                .map(|h| h.join(".hermes").join("state.db"))
        }
    }
}

impl NativeSessionResolver for HermesSessionResolver {
    fn pre_assign(
        &self,
        _user_args: &[String],
        _profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)> {
        None
    }

    fn discover(&self, ctx: &DiscoverCtx) -> Option<NativeSessionRef> {
        let db_path = Self::db_path(&ctx.env_paths)?;
        let conn = open_readonly_db(&db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT id, cwd, git_repo_root, started_at FROM sessions WHERE archived = 0 ORDER BY started_at DESC LIMIT 20",
            )
            .ok()?;

        let spawn_secs = ctx.effective_spawn_secs() as f64;
        let (target_raw, target_canon) = target_cwd_keys(&ctx.cwd);
        let rows = stmt
            .query_map([], |row| {
                let id: Option<String> = row.get(0)?;
                let cwd: Option<String> = row.get(1)?;
                let git_repo_root: Option<String> = row.get(2)?;
                let started_at: Option<f64> = row.get(3)?;
                Ok((id, cwd, git_repo_root, started_at))
            })
            .ok()?;

        let mut candidates = Vec::new();
        for row in rows.flatten() {
            let (Some(id), cwd, git_repo_root, Some(started_at)) = row else {
                continue;
            };
            if id.is_empty() || !started_at.is_finite() || started_at < spawn_secs {
                continue;
            }
            let effective_dir = cwd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    git_repo_root
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                });
            if effective_dir.is_some_and(|d| cwds_match(d, &target_raw, target_canon.as_deref())) {
                candidates.push(id);
                if candidates.len() > 1 {
                    return None;
                }
            }
        }
        finalize_unique_candidate(AgentType::Hermes, candidates, ctx.profile_id.as_deref())
    }

    fn resume_args(&self, r: &NativeSessionRef) -> Vec<String> {
        if !is_valid_native_session_id(AgentType::Hermes, &r.id) {
            return Vec::new();
        }
        vec!["--resume".to_string(), r.id.clone()]
    }
}

/// Session resolver for OpenCode CLI (`$XDG_DATA_HOME/opencode/opencode.db`, `-s <id>`).
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenCodeSessionResolver;

impl OpenCodeSessionResolver {
    fn db_path(env: &DiscoverEnvPaths) -> Option<PathBuf> {
        let base = env
            .xdg_data_home
            .clone()
            .or_else(|| env.home_dir.as_ref().map(|h| h.join(".local").join("share")))?;
        Some(base.join("opencode").join("opencode.db"))
    }
}

impl NativeSessionResolver for OpenCodeSessionResolver {
    fn pre_assign(
        &self,
        _user_args: &[String],
        _profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)> {
        None
    }

    fn discover(&self, ctx: &DiscoverCtx) -> Option<NativeSessionRef> {
        let db_path = Self::db_path(&ctx.env_paths)?;
        let conn = open_readonly_db(&db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT id, directory, time_created FROM session WHERE time_archived IS NULL ORDER BY time_created DESC LIMIT 20",
            )
            .ok()?;

        let spawn_ms = ctx.effective_spawn_ms();
        let (target_raw, target_canon) = target_cwd_keys(&ctx.cwd);
        let rows = stmt
            .query_map([], |row| {
                let id: Option<String> = row.get(0)?;
                let directory: Option<String> = row.get(1)?;
                let time_created: Option<i64> = row.get(2)?;
                Ok((id, directory, time_created))
            })
            .ok()?;

        let mut candidates = Vec::new();
        for row in rows.flatten() {
            let (Some(id), Some(directory), Some(time_created)) = row else {
                continue;
            };
            if id.is_empty() || time_created < spawn_ms {
                continue;
            }
            if cwds_match(&directory, &target_raw, target_canon.as_deref()) {
                candidates.push(id);
                if candidates.len() > 1 {
                    return None;
                }
            }
        }
        finalize_unique_candidate(AgentType::OpenCode, candidates, ctx.profile_id.as_deref())
    }

    fn resume_args(&self, r: &NativeSessionRef) -> Vec<String> {
        if !is_valid_native_session_id(AgentType::OpenCode, &r.id) {
            return Vec::new();
        }
        vec!["-s".to_string(), r.id.clone()]
    }
}

static CLAUDE_RESOLVER: ClaudeSessionResolver = ClaudeSessionResolver;
static CODEX_RESOLVER: CodexSessionResolver = CodexSessionResolver;
static AGY_RESOLVER: AgySessionResolver = AgySessionResolver;
static HERMES_RESOLVER: HermesSessionResolver = HermesSessionResolver;
static OPENCODE_RESOLVER: OpenCodeSessionResolver = OpenCodeSessionResolver;

/// Returns the native session resolver for `agent`, if one is implemented.
pub fn resolver_for_agent(agent: AgentType) -> Option<&'static dyn NativeSessionResolver> {
    match agent {
        AgentType::Claude => Some(&CLAUDE_RESOLVER),
        AgentType::Codex => Some(&CODEX_RESOLVER),
        AgentType::Agy => Some(&AGY_RESOLVER),
        AgentType::Hermes => Some(&HERMES_RESOLVER),
        AgentType::OpenCode => Some(&OPENCODE_RESOLVER),
        AgentType::Gemini | AgentType::Aider | AgentType::Custom => None,
    }
}

/// Runs `discover()` for `ctx.agent` and validates the returned ID against S18.
pub fn discover_for_agent(ctx: &DiscoverCtx) -> Option<NativeSessionRef> {
    let resolver = resolver_for_agent(ctx.agent)?;
    let found = resolver.discover(ctx)?;
    if !is_valid_native_session_id(ctx.agent, &found.id) {
        return None;
    }
    Some(found)
}

/// Discovered native session delivered from the background worker to the UI thread.
#[derive(Debug, Clone)]
pub struct DiscoveryResult {
    pub pane_id: String,
    pub session_id: String,
    pub agent: AgentType,
    pub native: NativeSessionRef,
}

enum DiscoveryRequest {
    Schedule {
        session_id: String,
        ctx: Box<DiscoverCtx>,
    },
    TriggerOnExit {
        pane_id: String,
        session_id: String,
    },
    Cancel {
        pane_id: String,
    },
}

struct PendingDiscoveryJob {
    session_id: String,
    ctx: DiscoverCtx,
    probes: VecDeque<Instant>,
}

/// Off-UI-thread scheduler that probes native session stores at +5s, +20s, +60s and on pane exit.
pub struct NativeDiscoveryWorker {
    tx: Sender<DiscoveryRequest>,
    rx: Receiver<DiscoveryResult>,
}

impl NativeDiscoveryWorker {
    pub fn new(egui_ctx: egui::Context) -> Self {
        Self::with_delays(Some(egui_ctx), DISCOVERY_DELAYS)
    }

    pub fn with_delays(egui_ctx: Option<egui::Context>, delays: [Duration; 3]) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<DiscoveryRequest>();
        let (evt_tx, evt_rx) = mpsc::channel::<DiscoveryResult>();

        std::thread::spawn(move || {
            let mut jobs: Vec<PendingDiscoveryJob> = Vec::new();

            let handle_request = |req: DiscoveryRequest, jobs: &mut Vec<PendingDiscoveryJob>| {
                match req {
                    DiscoveryRequest::Schedule { session_id, ctx } => {
                        jobs.retain(|j| j.ctx.pane_id != ctx.pane_id);
                        if !agent_supports_discovery(ctx.agent) {
                            return;
                        }
                        let base = Instant::now();
                        let probes = delays.iter().map(|d| base + *d).collect();
                        jobs.push(PendingDiscoveryJob {
                            session_id,
                            ctx: *ctx,
                            probes,
                        });
                    }
                    DiscoveryRequest::TriggerOnExit {
                        pane_id,
                        session_id,
                    } => {
                        if let Some(pos) = jobs
                            .iter()
                            .position(|j| j.ctx.pane_id == pane_id && j.session_id == session_id)
                        {
                            let job = jobs.swap_remove(pos);
                            if let Some(native) = discover_for_agent(&job.ctx) {
                                let _ = evt_tx.send(DiscoveryResult {
                                    pane_id: job.ctx.pane_id,
                                    session_id: job.session_id,
                                    agent: job.ctx.agent,
                                    native,
                                });
                                if let Some(ref ctx) = egui_ctx {
                                    ctx.request_repaint();
                                }
                            }
                        }
                    }
                    DiscoveryRequest::Cancel { pane_id } => {
                        jobs.retain(|j| j.ctx.pane_id != pane_id);
                    }
                }
            };

            loop {
                let next_deadline = jobs.iter().filter_map(|j| j.probes.front().copied()).min();
                let wait_res = match next_deadline {
                    Some(deadline) => {
                        let timeout = deadline.saturating_duration_since(Instant::now());
                        match req_rx.recv_timeout(timeout) {
                            Ok(req) => Some(Ok(req)),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => Some(Err(())),
                        }
                    }
                    None => match req_rx.recv() {
                        Ok(req) => Some(Ok(req)),
                        Err(_) => Some(Err(())),
                    },
                };

                if let Some(res) = wait_res {
                    match res {
                        Ok(req) => {
                            handle_request(req, &mut jobs);
                            while let Ok(more) = req_rx.try_recv() {
                                handle_request(more, &mut jobs);
                            }
                        }
                        Err(()) => break,
                    }
                }

                let now = Instant::now();
                let mut i = 0;
                while i < jobs.len() {
                    let mut due = false;
                    while jobs[i].probes.front().is_some_and(|t| *t <= now) {
                        jobs[i].probes.pop_front();
                        due = true;
                    }
                    if due {
                        if let Some(native) = discover_for_agent(&jobs[i].ctx) {
                            let job = jobs.swap_remove(i);
                            let _ = evt_tx.send(DiscoveryResult {
                                pane_id: job.ctx.pane_id,
                                session_id: job.session_id,
                                agent: job.ctx.agent,
                                native,
                            });
                            if let Some(ref ctx) = egui_ctx {
                                ctx.request_repaint();
                            }
                            continue;
                        }
                    }
                    i += 1;
                }
            }
        });

        Self {
            tx: req_tx,
            rx: evt_rx,
        }
    }

    pub fn schedule(&self, session_id: String, ctx: DiscoverCtx) {
        let _ = self.tx.send(DiscoveryRequest::Schedule {
            session_id,
            ctx: Box::new(ctx),
        });
    }

    pub fn trigger_on_exit(&self, pane_id: &str, session_id: &str) {
        let _ = self.tx.send(DiscoveryRequest::TriggerOnExit {
            pane_id: pane_id.to_string(),
            session_id: session_id.to_string(),
        });
    }

    pub fn cancel(&self, pane_id: &str) {
        let _ = self.tx.send(DiscoveryRequest::Cancel {
            pane_id: pane_id.to_string(),
        });
    }

    pub fn try_recv(&self) -> Option<DiscoveryResult> {
        self.rx.try_recv().ok()
    }
}

/// Builds fresh-launch CLI args (including Claude `--name` and pinned `--session-id` when eligible)
/// and returns the pre-assigned `NativeSessionRef` to store on `PaneState`.
pub fn prepare_fresh_launch_args_and_native(
    agent: AgentType,
    base_args: &[String],
    display_name: &str,
    profile_id: Option<&str>,
) -> (Vec<String>, Option<NativeSessionRef>) {
    let mut launch_args = claude_launch_args_with_name(agent, base_args, display_name);
    let native = if let Some((extra_args, native_ref)) =
        resolver_for_agent(agent).and_then(|r| r.pre_assign(base_args, profile_id))
    {
        launch_args.extend(extra_args);
        Some(native_ref)
    } else {
        None
    };
    (launch_args, native)
}

/// Resolves CLI arguments for waking a dormant pane with `WakeStrategy::Resume`.
///
/// Uses `NativeSessionResolver::resume_args` when `pane.native` is present and produces
/// non-empty args; otherwise falls back to `resolve_native_resume_args(pane.agent, &pane.cwd)`.
pub fn resolve_wake_resume_args(pane: &PaneState) -> Vec<String> {
    let mut args = if let Some(native) = pane.native.as_ref() {
        let resolved = resolver_for_agent(pane.agent)
            .map(|r| r.resume_args(native))
            .unwrap_or_default();
        if resolved.is_empty() {
            resolve_native_resume_args(pane.agent, &pane.cwd)
        } else {
            resolved
        }
    } else {
        resolve_native_resume_args(pane.agent, &pane.cwd)
    };
    for a in &pane.args {
        if !args.contains(a) {
            args.push(a.clone());
        }
    }
    args
}

fn flag_value<'a>(args: &'a [String], long_flags: &[&str]) -> Option<&'a str> {
    for (idx, arg) in args.iter().enumerate() {
        for flag in long_flags {
            if arg == flag {
                return args.get(idx + 1).map(String::as_str);
            }
            if let Some(rest) = arg.strip_prefix(flag).and_then(|s| s.strip_prefix('=')) {
                return Some(rest);
            }
        }
    }
    None
}

/// Extracts an explicit native session ID from user/profile launch args if present and valid (S18/S21).
pub fn extract_explicit_native_id(agent: AgentType, args: &[String]) -> Option<String> {
    let candidate = match agent {
        AgentType::Claude => flag_value(args, &["--session-id", "--resume", "-r"]),
        AgentType::Codex => {
            let mut found = None;
            for (idx, a) in args.iter().enumerate() {
                if a == "resume" {
                    if let Some(next) = args.get(idx + 1) {
                        if !next.starts_with('-') {
                            found = Some(next.as_str());
                        }
                    }
                    break;
                }
            }
            found
        }
        AgentType::Agy => flag_value(args, &["--conversation"]),
        AgentType::Hermes => flag_value(args, &["--resume"]),
        AgentType::OpenCode => flag_value(args, &["-s", "--session"]),
        AgentType::Gemini | AgentType::Aider | AgentType::Custom => None,
    }?;
    let trimmed = candidate.trim();
    if is_valid_native_session_id(agent, trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// S21: In-memory registry preventing the same native CLI session from being live in two panes simultaneously.
#[derive(Debug, Default, Clone)]
pub struct LiveNativeSessionRegistry {
    active: HashMap<(AgentType, String), String>,
}

impl LiveNativeSessionRegistry {
    fn canonical_key(agent: AgentType, id: &str) -> String {
        let trimmed = id.trim();
        if agent == AgentType::Claude {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        }
    }

    /// Returns the pane ID currently holding `(agent, native_id)` live, if any.
    pub fn owner_of(&self, agent: AgentType, native_id: &str) -> Option<&str> {
        let key = Self::canonical_key(agent, native_id);
        self.active.get(&(agent, key)).map(String::as_str)
    }

    /// Attempts to lock `(agent, native_id)` for `pane_id`.
    /// Returns `Err(existing_owner_pane_id)` if another pane already holds it live.
    pub fn try_acquire(
        &mut self,
        agent: AgentType,
        native_id: &str,
        pane_id: &str,
    ) -> Result<(), String> {
        if !is_valid_native_session_id(agent, native_id) {
            return Ok(());
        }
        let key = (agent, Self::canonical_key(agent, native_id));
        if let Some(owner) = self.active.get(&key) {
            if owner != pane_id {
                return Err(owner.clone());
            }
        }
        self.active.insert(key, pane_id.to_string());
        Ok(())
    }

    /// Releases any native session lock held by `pane_id`.
    pub fn release_pane(&mut self, pane_id: &str) {
        self.active.retain(|_, owner| owner != pane_id);
    }

    /// Removes locks for panes whose process is no longer live.
    pub fn prune_non_live(&mut self, mut is_pane_live: impl FnMut(&str) -> bool) {
        self.active.retain(|_, owner| is_pane_live(owner));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ExecutionPolicy, PaneLifecycle, PaneRect};

    fn sample_pane(agent: AgentType, args: Vec<String>, native: Option<NativeSessionRef>) -> PaneState {
        PaneState {
            id: "pane-1".to_string(),
            session_id: String::new(),
            agent,
            title: agent.short_badge().to_string(),
            profile_id: Some("prof-1".to_string()),
            profile_alias: Some("work".to_string()),
            worktree_branch: None,
            cwd: "C:\\repo".to_string(),
            args,
            is_maximized: false,
            is_floating: false,
            floating_rect: PaneRect {
                x: 0.0,
                y: 0.0,
                width: 600.0,
                height: 400.0,
            },
            z_index: 100,
            font_size: 13.0,
            lifecycle: PaneLifecycle::Dormant {
                last_exit: Some(0),
                snapshot_lines: Vec::new(),
            },
            policy: ExecutionPolicy::Guarded,
            base_branch: None,
            role_alias: Some("@builder".to_string()),
            custom_title: Some("Builder".to_string()),
            color_idx: Some(0),
            native,
            last_active_at: None,
        }
    }

    #[test]
    fn claude_pre_assign_generates_uuidv4_and_session_id_arg() {
        let resolver = ClaudeSessionResolver;
        let (extra_args, native) = resolver
            .pre_assign(&["--model".into(), "sonnet".into()], Some("prof-work"))
            .expect("Claude fresh spawn must pre-assign a UUIDv4");

        assert_eq!(extra_args.len(), 2);
        assert_eq!(extra_args[0], "--session-id");
        assert_eq!(extra_args[1], native.id);

        let parsed = uuid::Uuid::parse_str(&native.id).expect("id must be valid UUID");
        assert_eq!(parsed.get_version_num(), 4);
        assert!(native.exact);
        assert_eq!(native.profile_id.as_deref(), Some("prof-work"));
        assert!(native.captured_at > 0);
    }

    #[test]
    fn claude_pre_assign_skips_when_user_already_passed_session_or_resume_flags() {
        let resolver = ClaudeSessionResolver;
        let cases: &[&[&str]] = &[
            &["--resume", "11111111-1111-4111-8111-111111111111"],
            &["--resume=11111111-1111-4111-8111-111111111111"],
            &["-r", "11111111-1111-4111-8111-111111111111"],
            &["-r=11111111-1111-4111-8111-111111111111"],
            &["--continue"],
            &["--continue=true"],
            &["-c"],
            &["-c=1"],
            &["--session-id", "11111111-1111-4111-8111-111111111111"],
            &["--session-id=11111111-1111-4111-8111-111111111111"],
        ];
        for raw in cases {
            let args: Vec<String> = raw.iter().map(|s| (*s).to_string()).collect();
            assert!(
                resolver.pre_assign(&args, None).is_none(),
                "expected pre_assign to skip when args contain {args:?}"
            );
        }
    }

    #[test]
    fn claude_resume_args_validates_uuid_and_rejects_malformed_ids_s18() {
        let resolver = ClaudeSessionResolver;
        let valid_id = "11111111-1111-4111-8111-111111111111".to_string();
        let valid_ref = NativeSessionRef {
            id: valid_id.clone(),
            exact: true,
            profile_id: None,
            captured_at: 1_700_000_000,
        };
        assert_eq!(resolver.resume_args(&valid_ref), vec!["--resume", &valid_id]);

        let invalid_ids = [
            "",
            "not-a-uuid",
            "../evil",
            "--dangerously-skip-permissions",
            "{11111111-1111-4111-8111-111111111111}",
            "urn:uuid:11111111-1111-4111-8111-111111111111",
            "11111111111141118111111111111111",
        ];
        for bad in invalid_ids {
            assert!(!is_valid_native_session_id(AgentType::Claude, bad));
            let bad_ref = NativeSessionRef {
                id: bad.to_string(),
                exact: true,
                profile_id: None,
                captured_at: 1_700_000_000,
            };
            assert!(
                resolver.resume_args(&bad_ref).is_empty(),
                "Claude resume_args must reject invalid id '{bad}'"
            );
        }

        // Non-Claude S18 ID validation
        assert!(is_valid_native_session_id(AgentType::OpenCode, "ses_dc8b165f8ffe35lhQZ2w50DEmC"));
        assert!(is_valid_native_session_id(AgentType::Hermes, "20261202_204000_ab12cd"));
        assert!(!is_valid_native_session_id(AgentType::Codex, "."));
        assert!(!is_valid_native_session_id(AgentType::Codex, ".."));
        assert!(!is_valid_native_session_id(AgentType::Codex, "-flag"));
        assert!(!is_valid_native_session_id(AgentType::Codex, "a/b"));
        assert!(!is_valid_native_session_id(AgentType::Codex, &"a".repeat(129)));
    }

    #[test]
    fn resolve_wake_resume_args_prefers_native_and_falls_back() {
        let id = "22222222-2222-4222-8222-222222222222".to_string();
        let pane_with_native = sample_pane(
            AgentType::Claude,
            vec!["--model".into(), "sonnet".into()],
            Some(NativeSessionRef {
                id: id.clone(),
                exact: true,
                profile_id: Some("prof-1".into()),
                captured_at: 1_700_000_000,
            }),
        );
        assert_eq!(
            resolve_wake_resume_args(&pane_with_native),
            vec!["--resume", &id, "--model", "sonnet"]
        );

        let pane_without_native =
            sample_pane(AgentType::Claude, vec!["--model".into(), "sonnet".into()], None);
        assert_eq!(
            resolve_wake_resume_args(&pane_without_native),
            vec!["--continue", "--model", "sonnet"]
        );

        let pane_with_corrupt_native = sample_pane(
            AgentType::Claude,
            vec![],
            Some(NativeSessionRef {
                id: "bad/../id".into(),
                exact: true,
                profile_id: None,
                captured_at: 1_700_000_000,
            }),
        );
        assert_eq!(
            resolve_wake_resume_args(&pane_with_corrupt_native),
            vec!["--continue"]
        );
    }

    #[test]
    fn prepare_fresh_launch_args_combines_name_and_session_id() {
        let (args, native) = prepare_fresh_launch_args_and_native(
            AgentType::Claude,
            &["--model".into(), "opus".into()],
            "Builder",
            Some("p-1"),
        );
        let native = native.expect("fresh Claude launch must yield NativeSessionRef");
        assert_eq!(
            args,
            vec![
                "--model",
                "opus",
                "--name",
                "Builder",
                "--session-id",
                &native.id
            ]
        );

        let (skipped_args, skipped_native) = prepare_fresh_launch_args_and_native(
            AgentType::Claude,
            &["-c".into()],
            "Builder",
            None,
        );
        assert!(skipped_native.is_none());
        assert_eq!(skipped_args, vec!["-c", "--name", "Builder"]);

        let (codex_args, codex_native) = prepare_fresh_launch_args_and_native(
            AgentType::Codex,
            &["--model".into(), "o3".into()],
            "Codex 1",
            None,
        );
        assert!(codex_native.is_none());
        assert_eq!(codex_args, vec!["--model", "o3"]);
    }

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "aqro_native_disc_{label}_{}",
                uuid::Uuid::new_v4().simple()
            ));
            fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup_codex_db(db_path: &Path) -> rusqlite::Connection {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let conn = rusqlite::Connection::open(db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY,
                cwd TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                created_at_ms INTEGER NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0,
                source TEXT,
                name TEXT
            );",
        )
        .unwrap();
        conn
    }

    fn setup_agy_db(db_path: &Path) -> rusqlite::Connection {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let conn = rusqlite::Connection::open(db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                workspace_uris TEXT,
                last_user_input_time TEXT,
                last_modified_time TEXT,
                status TEXT
            );",
        )
        .unwrap();
        conn
    }

    fn setup_hermes_db(db_path: &Path) -> rusqlite::Connection {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let conn = rusqlite::Connection::open(db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                source TEXT,
                cwd TEXT,
                git_repo_root TEXT,
                started_at REAL,
                title TEXT,
                archived INTEGER NOT NULL DEFAULT 0
            );",
        )
        .unwrap();
        conn
    }

    fn setup_opencode_db(db_path: &Path) -> rusqlite::Connection {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let conn = rusqlite::Connection::open(db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE session (
                id TEXT PRIMARY KEY,
                directory TEXT NOT NULL,
                title TEXT,
                time_created INTEGER NOT NULL,
                time_updated INTEGER NOT NULL,
                time_archived INTEGER
            );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn codex_discover_handles_verbatim_paths_ambiguity_and_s18() {
        let tmp = TempDirGuard::new("codex");
        let codex_home = tmp.path().join(".codex");
        let db_path = codex_home.join("state_5.sqlite");
        let conn = setup_codex_db(&db_path);

        let spawn_ms = 1_796_224_150_000_i64;
        // Older session before spawn -> ignored
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0, 'cli', NULL)",
            rusqlite::params![
                "01a2374d-0000-0000-0000-000000000001",
                r"\\?\C:\repo\proj",
                spawn_ms / 1000 - 10,
                spawn_ms - 10_000
            ],
        )
        .unwrap();
        // Archived session after spawn -> ignored
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 1, 'cli', NULL)",
            rusqlite::params![
                "01a2374d-0000-0000-0000-000000000002",
                r"\\?\C:\repo\proj",
                spawn_ms / 1000 + 1,
                spawn_ms + 1_000
            ],
        )
        .unwrap();
        // Different cwd -> ignored
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0, 'cli', NULL)",
            rusqlite::params![
                "01a2374d-0000-0000-0000-000000000003",
                r"\\?\C:\repo\other",
                spawn_ms / 1000 + 2,
                spawn_ms + 2_000
            ],
        )
        .unwrap();
        // Unique matching session with \\?\ prefix
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0, 'cli', NULL)",
            rusqlite::params![
                "01a2374d-1111-2222-3333-44444444bc1c",
                r"\\?\C:\repo\proj",
                spawn_ms / 1000 + 3,
                spawn_ms + 3_000
            ],
        )
        .unwrap();

        let ctx = DiscoverCtx {
            pane_id: "pane-codex".into(),
            agent: AgentType::Codex,
            cwd: r"C:\repo\proj".into(),
            profile_id: Some("prof-codex".into()),
            spawn_at: spawn_ms / 1000,
            spawn_at_ms: spawn_ms,
            env_paths: DiscoverEnvPaths {
                codex_home: Some(codex_home.clone()),
                ..Default::default()
            },
        };

        let found = discover_for_agent(&ctx).expect("unique Codex thread must resolve");
        assert_eq!(found.id, "01a2374d-1111-2222-3333-44444444bc1c");
        assert!(found.exact);
        assert_eq!(found.profile_id.as_deref(), Some("prof-codex"));

        let pane = sample_pane(AgentType::Codex, vec![], Some(found));
        assert_eq!(
            resolve_wake_resume_args(&pane),
            vec!["resume", "01a2374d-1111-2222-3333-44444444bc1c"]
        );

        // Second matching thread in same cwd -> ambiguous -> None
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0, 'cli', NULL)",
            rusqlite::params![
                "01a2374d-1111-2222-3333-55555555bc1c",
                r"C:/repo/proj/",
                spawn_ms / 1000 + 4,
                spawn_ms + 4_000
            ],
        )
        .unwrap();
        assert!(
            discover_for_agent(&ctx).is_none(),
            "ambiguous Codex threads in same cwd must leave native = None"
        );

        // S18: poisoned ID in a single matching row must be rejected
        conn.execute("DELETE FROM threads", []).unwrap();
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0, 'cli', NULL)",
            rusqlite::params![
                "../malicious-id",
                r"\\?\C:\repo\proj",
                spawn_ms / 1000 + 5,
                spawn_ms + 5_000
            ],
        )
        .unwrap();
        assert!(
            discover_for_agent(&ctx).is_none(),
            "S18 must reject invalid Codex session ID"
        );
    }

    #[test]
    fn agy_discover_parses_file_uris_utc_timestamps_ambiguity_and_s18() {
        let tmp = TempDirGuard::new("agy");
        let db_path = tmp
            .path()
            .join(".gemini")
            .join("antigravity-cli")
            .join("conversation_summaries.db");
        let conn = setup_agy_db(&db_path);

        // 2026-12-02T15:11:10.000Z
        let spawn_ms = chrono::DateTime::parse_from_rfc3339("2026-12-02T15:11:10.000Z")
            .unwrap()
            .timestamp_millis();

        // Older conversation -> ignored
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, 'CASCADE_RUN_STATUS_IDLE')",
            rusqlite::params![
                "83276d5a-0000-0000-0000-000000000001",
                r#"["file:///C:/Users/dev/My%20Repo"]"#,
                "2026-12-02 15:10:00.000+00:00",
                "2026-12-02 15:10:05.123456+00:00"
            ],
        )
        .unwrap();
        // Matching conversation with space-separated RFC3339 + 7 fractional digits + %20 URI
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, 'CASCADE_RUN_STATUS_IDLE')",
            rusqlite::params![
                "83276d5a-aaaa-bbbb-cccc-111111116f7e",
                r#"["file:///C:/Users/dev/My%20Repo"]"#,
                "2026-12-02 15:11:11.000+00:00",
                "2026-12-02 15:11:12.0962688+00:00"
            ],
        )
        .unwrap();

        let ctx = DiscoverCtx {
            pane_id: "pane-agy".into(),
            agent: AgentType::Agy,
            cwd: r"C:\Users\dev\My Repo".into(),
            profile_id: None,
            spawn_at: spawn_ms / 1000,
            spawn_at_ms: spawn_ms,
            env_paths: DiscoverEnvPaths {
                home_dir: Some(tmp.path().to_path_buf()),
                ..Default::default()
            },
        };

        let found = discover_for_agent(&ctx).expect("unique Agy conversation must resolve");
        assert_eq!(found.id, "83276d5a-aaaa-bbbb-cccc-111111116f7e");
        assert!(found.exact);

        let pane = sample_pane(AgentType::Agy, vec![], Some(found));
        assert_eq!(
            resolve_wake_resume_args(&pane),
            vec!["--conversation", "83276d5a-aaaa-bbbb-cccc-111111116f7e"]
        );

        // Second matching conversation -> ambiguous -> None
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, 'CASCADE_RUN_STATUS_IDLE')",
            rusqlite::params![
                "83276d5a-aaaa-bbbb-cccc-222222226f7e",
                r#"["file:///C:/Users/dev/My%20Repo"]"#,
                "2026-12-02 15:11:13.000+00:00",
                "2026-12-02 15:11:14.000+00:00"
            ],
        )
        .unwrap();
        assert!(discover_for_agent(&ctx).is_none());

        // S18: invalid ID rejected
        conn.execute("DELETE FROM conversation_summaries", []).unwrap();
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, 'CASCADE_RUN_STATUS_IDLE')",
            rusqlite::params![
                "--evil-flag",
                r#"["file:///C:/Users/dev/My%20Repo"]"#,
                "2026-12-02 15:11:15.000+00:00",
                "2026-12-02 15:11:16.000+00:00"
            ],
        )
        .unwrap();
        assert!(discover_for_agent(&ctx).is_none());
    }

    #[test]
    fn hermes_discover_uses_hermes_home_or_localappdata_handles_ambiguity_and_s18() {
        let tmp = TempDirGuard::new("hermes");
        let local_app = tmp.path().join("AppData").join("Local");
        let db_path = local_app.join("hermes").join("state.db");
        let conn = setup_hermes_db(&db_path);

        let spawn_secs = 1_796_224_800_i64;
        // Subdir session with parent git_repo_root must NOT falsely match pane in parent repo
        conn.execute(
            "INSERT INTO sessions VALUES (?1, 'cli', ?2, ?3, ?4, 'subdir', 0)",
            rusqlite::params![
                "20261202_204000_sub001",
                r"C:\repo\subdir",
                r"C:\repo",
                (spawn_secs + 1) as f64
            ],
        )
        .unwrap();
        // Matching session in C:\repo
        conn.execute(
            "INSERT INTO sessions VALUES (?1, 'cli', ?2, ?3, ?4, 'main', 0)",
            rusqlite::params![
                "20261202_204000_ab12cd",
                r"C:\repo",
                r"C:\repo",
                (spawn_secs + 2) as f64
            ],
        )
        .unwrap();

        let ctx = DiscoverCtx {
            pane_id: "pane-hermes".into(),
            agent: AgentType::Hermes,
            cwd: r"C:\repo".into(),
            profile_id: Some("p-h".into()),
            spawn_at: spawn_secs,
            spawn_at_ms: spawn_secs * 1000,
            env_paths: DiscoverEnvPaths {
                home_dir: Some(tmp.path().to_path_buf()),
                local_app_data: Some(local_app.clone()),
                ..Default::default()
            },
        };

        let found = discover_for_agent(&ctx).expect("Hermes session in LOCALAPPDATA must resolve");
        assert_eq!(found.id, "20261202_204000_ab12cd");
        let pane = sample_pane(AgentType::Hermes, vec![], Some(found));
        assert_eq!(
            resolve_wake_resume_args(&pane),
            vec!["--resume", "20261202_204000_ab12cd"]
        );

        // Explicit HERMES_HOME overrides LOCALAPPDATA
        let custom_hermes_home = tmp.path().join("custom_hermes");
        let custom_conn = setup_hermes_db(&custom_hermes_home.join("state.db"));
        custom_conn
            .execute(
                "INSERT INTO sessions VALUES (?1, 'cli', NULL, ?2, ?3, 'fallback-root', 0)",
                rusqlite::params![
                    "20261202_204100_ef9900",
                    r"C:\repo",
                    (spawn_secs + 3) as f64
                ],
            )
            .unwrap();
        let mut custom_ctx = ctx.clone();
        custom_ctx.env_paths.hermes_home = Some(custom_hermes_home);
        let custom_found =
            discover_for_agent(&custom_ctx).expect("HERMES_HOME must override default path");
        assert_eq!(custom_found.id, "20261202_204100_ef9900");

        // Ambiguous in custom_hermes_home -> None
        custom_conn
            .execute(
                "INSERT INTO sessions VALUES (?1, 'cli', ?2, ?2, ?3, 'dup', 0)",
                rusqlite::params![
                    "20261202_204200_dup111",
                    r"C:\repo",
                    (spawn_secs + 4) as f64
                ],
            )
            .unwrap();
        assert!(discover_for_agent(&custom_ctx).is_none());

        // S18: invalid ID rejected
        custom_conn.execute("DELETE FROM sessions", []).unwrap();
        custom_conn
            .execute(
                "INSERT INTO sessions VALUES (?1, 'cli', ?2, ?2, ?3, 'bad', 0)",
                rusqlite::params!["bad/id", r"C:\repo", (spawn_secs + 5) as f64],
            )
            .unwrap();
        assert!(discover_for_agent(&custom_ctx).is_none());
    }

    #[test]
    fn opencode_discover_normalizes_slashes_handles_ambiguity_and_s18() {
        let tmp = TempDirGuard::new("opencode");
        let xdg_data = tmp.path().join(".local").join("share");
        let db_path = xdg_data.join("opencode").join("opencode.db");
        let conn = setup_opencode_db(&db_path);

        let spawn_ms = 1_796_224_200_000_i64;
        // Archived -> ignored
        conn.execute(
            "INSERT INTO session VALUES (?1, ?2, 'old', ?3, ?3, ?3)",
            rusqlite::params![
                "ses_archived001",
                "C:/work/app",
                spawn_ms + 1_000
            ],
        )
        .unwrap();
        // Matching active session with forward slashes
        conn.execute(
            "INSERT INTO session VALUES (?1, ?2, 'active', ?3, ?3, NULL)",
            rusqlite::params![
                "ses_dc8b165f8ffe35lhQZ2w50DEmC",
                "C:/work/app",
                spawn_ms + 2_000
            ],
        )
        .unwrap();

        let ctx = DiscoverCtx {
            pane_id: "pane-oc".into(),
            agent: AgentType::OpenCode,
            cwd: r"C:\work\app".into(),
            profile_id: None,
            spawn_at: spawn_ms / 1000,
            spawn_at_ms: spawn_ms,
            env_paths: DiscoverEnvPaths {
                xdg_data_home: Some(xdg_data),
                ..Default::default()
            },
        };

        let found = discover_for_agent(&ctx).expect("unique OpenCode session must resolve");
        assert_eq!(found.id, "ses_dc8b165f8ffe35lhQZ2w50DEmC");
        let pane = sample_pane(AgentType::OpenCode, vec![], Some(found));
        assert_eq!(
            resolve_wake_resume_args(&pane),
            vec!["-s", "ses_dc8b165f8ffe35lhQZ2w50DEmC"]
        );

        // Second matching session -> ambiguous -> None
        conn.execute(
            "INSERT INTO session VALUES (?1, ?2, 'dup', ?3, ?3, NULL)",
            rusqlite::params!["ses_second002", "C:/work/app/", spawn_ms + 3_000],
        )
        .unwrap();
        assert!(discover_for_agent(&ctx).is_none());

        // S18: invalid ID rejected
        conn.execute("DELETE FROM session", []).unwrap();
        conn.execute(
            "INSERT INTO session VALUES (?1, ?2, 'bad', ?3, ?3, NULL)",
            rusqlite::params!["ses with space", "C:/work/app", spawn_ms + 4_000],
        )
        .unwrap();
        assert!(discover_for_agent(&ctx).is_none());
    }

    #[test]
    fn discovery_worker_probes_schedule_and_trigger_on_exit_off_ui_thread() {
        assert_eq!(
            DISCOVERY_DELAYS,
            [
                Duration::from_secs(5),
                Duration::from_secs(20),
                Duration::from_secs(60)
            ]
        );

        let tmp = TempDirGuard::new("worker");
        let codex_home = tmp.path().join(".codex");
        let db_path = codex_home.join("state_5.sqlite");
        let spawn_ms = 1_796_225_000_000_i64;

        let worker = NativeDiscoveryWorker::with_delays(
            None,
            [
                Duration::from_millis(15),
                Duration::from_millis(45),
                Duration::from_millis(90),
            ],
        );

        let ctx1 = DiscoverCtx {
            pane_id: "pane-1".into(),
            agent: AgentType::Codex,
            cwd: r"C:\repo\w1".into(),
            profile_id: None,
            spawn_at: spawn_ms / 1000,
            spawn_at_ms: spawn_ms,
            env_paths: DiscoverEnvPaths {
                codex_home: Some(codex_home.clone()),
                ..Default::default()
            },
        };
        worker.schedule("sess-1".into(), ctx1);

        // Simulate delayed DB creation after the first probe already ran
        std::thread::sleep(Duration::from_millis(25));
        let conn = setup_codex_db(&db_path);
        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0, 'cli', NULL)",
            rusqlite::params![
                "01a2374d-aaaa-bbbb-cccc-000000000001",
                r"\\?\C:\repo\w1",
                spawn_ms / 1000 + 1,
                spawn_ms + 1_000
            ],
        )
        .unwrap();

        let mut got = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(res) = worker.try_recv() {
                got = Some(res);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let res = got.expect("worker must deliver discovered session on later scheduled probe");
        assert_eq!(res.pane_id, "pane-1");
        assert_eq!(res.session_id, "sess-1");
        assert_eq!(res.native.id, "01a2374d-aaaa-bbbb-cccc-000000000001");

        // Now test on-exit trigger for a pane whose timed probes haven't fired yet
        let xdg_data = tmp.path().join("xdg");
        let oc_db = xdg_data.join("opencode").join("opencode.db");
        let oc_conn = setup_opencode_db(&oc_db);
        let slow_worker = NativeDiscoveryWorker::with_delays(
            None,
            [
                Duration::from_secs(30),
                Duration::from_secs(60),
                Duration::from_secs(120),
            ],
        );
        let ctx2 = DiscoverCtx {
            pane_id: "pane-2".into(),
            agent: AgentType::OpenCode,
            cwd: r"C:\repo\w2".into(),
            profile_id: None,
            spawn_at: spawn_ms / 1000,
            spawn_at_ms: spawn_ms,
            env_paths: DiscoverEnvPaths {
                xdg_data_home: Some(xdg_data),
                ..Default::default()
            },
        };
        slow_worker.schedule("sess-2".into(), ctx2);
        oc_conn
            .execute(
                "INSERT INTO session VALUES (?1, ?2, 'on-exit', ?3, ?3, NULL)",
                rusqlite::params!["ses_exit_found_99", "C:/repo/w2", spawn_ms + 500],
            )
            .unwrap();
        slow_worker.trigger_on_exit("pane-2", "sess-2");

        let mut exit_got = None;
        let deadline2 = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline2 {
            if let Some(res) = slow_worker.try_recv() {
                exit_got = Some(res);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let exit_res = exit_got.expect("trigger_on_exit must probe immediately off UI thread");
        assert_eq!(exit_res.pane_id, "pane-2");
        assert_eq!(exit_res.native.id, "ses_exit_found_99");
    }

    #[test]
    fn live_native_session_registry_blocks_duplicate_and_allows_after_release() {
        let mut reg = LiveNativeSessionRegistry::default();
        let uuid_upper = "11111111-1111-4111-8111-11111111111A";
        let uuid_lower = "11111111-1111-4111-8111-11111111111a";

        assert!(reg.try_acquire(AgentType::Claude, uuid_lower, "pane-1").is_ok());
        // Idempotent for same pane
        assert!(reg.try_acquire(AgentType::Claude, uuid_lower, "pane-1").is_ok());
        // Different pane with same UUID (even different case) is blocked (S21)
        assert_eq!(
            reg.try_acquire(AgentType::Claude, uuid_upper, "pane-2"),
            Err("pane-1".to_string())
        );
        assert_eq!(reg.owner_of(AgentType::Claude, uuid_upper), Some("pane-1"));

        // Different agent with same string is independent
        assert!(reg.try_acquire(AgentType::Codex, uuid_lower, "pane-3").is_ok());

        // Release pane-1 -> pane-2 can now acquire
        reg.release_pane("pane-1");
        assert_eq!(reg.owner_of(AgentType::Claude, uuid_lower), None);
        assert!(reg.try_acquire(AgentType::Claude, uuid_lower, "pane-2").is_ok());

        // Prune non-live
        reg.prune_non_live(|pid| pid == "pane-3");
        assert_eq!(reg.owner_of(AgentType::Claude, uuid_lower), None);
        assert_eq!(reg.owner_of(AgentType::Codex, uuid_lower), Some("pane-3"));
    }

    #[test]
    fn extract_explicit_native_id_parses_agent_flags() {
        let id = "11111111-1111-4111-8111-111111111111";
        assert_eq!(
            extract_explicit_native_id(AgentType::Claude, &["--resume".into(), id.into()]),
            Some(id.to_string())
        );
        assert_eq!(
            extract_explicit_native_id(AgentType::Claude, &[format!("--session-id={id}")]),
            Some(id.to_string())
        );
        assert_eq!(
            extract_explicit_native_id(AgentType::Codex, &["resume".into(), "--last".into()]),
            None
        );
        assert_eq!(
            extract_explicit_native_id(AgentType::Codex, &["resume".into(), "01a2374d-1".into()]),
            Some("01a2374d-1".to_string())
        );
        assert_eq!(
            extract_explicit_native_id(AgentType::Agy, &["--conversation".into(), "conv-123".into()]),
            Some("conv-123".to_string())
        );
        assert_eq!(
            extract_explicit_native_id(AgentType::OpenCode, &["-s".into(), "ses_abc".into()]),
            Some("ses_abc".to_string())
        );
    }
}
