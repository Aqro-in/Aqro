//! F2: `NativeSessionRef`, per-agent session resolvers, and background session discovery.

use crate::crew::identity::claude_launch_args_with_name;
use crate::managers::session_store::resolve_native_resume_args;
use crate::types::{AgentType, PaneState};

pub use crate::types::NativeSessionRef;

/// Maximum length for non-UUID native session identifiers (S18).
pub const MAX_NATIVE_SESSION_ID_LEN: usize = 128;

/// Context passed to background post-spawn session discovery (Step 2.2).
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct DiscoverCtx {
    pub pane_id: String,
    pub agent: AgentType,
    pub cwd: String,
    pub profile_id: Option<String>,
    pub spawn_at: i64,
}

/// Per-agent strategy for pre-assigning, discovering, and resuming native CLI conversations.
pub trait NativeSessionResolver: Send + Sync {
    /// Extra CLI args for a new session plus the pinned `NativeSessionRef`, if pre-assignable.
    fn pre_assign(
        &self,
        user_args: &[String],
        profile_id: Option<&str>,
    ) -> Option<(Vec<String>, NativeSessionRef)>;

    /// Background discovery after spawn (runs off the UI thread; implemented per agent in Step 2.2).
    #[allow(dead_code)]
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

static CLAUDE_RESOLVER: ClaudeSessionResolver = ClaudeSessionResolver;

/// Returns the native session resolver for `agent`, if one is implemented.
pub fn resolver_for_agent(agent: AgentType) -> Option<&'static dyn NativeSessionResolver> {
    match agent {
        AgentType::Claude => Some(&CLAUDE_RESOLVER),
        AgentType::Codex
        | AgentType::Gemini
        | AgentType::OpenCode
        | AgentType::Aider
        | AgentType::Agy
        | AgentType::Hermes
        | AgentType::Custom => None,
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
}
