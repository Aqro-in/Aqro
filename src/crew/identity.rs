//! F1: Agent display name and `@handle` validation, uniqueness, and auto-naming.

use std::collections::HashSet;
use std::fmt;

use crate::theme::CREW_PALETTE_LEN;
use crate::types::{AgentType, PaneState, Workspace};

/// Maximum character length for an agent's display name (S26).
pub const MAX_NAME_LEN: usize = 32;

/// Maximum character length for the handle body after `@` (S26: `@[a-z0-9][a-z0-9_-]{0,23}`).
pub const MAX_HANDLE_BODY_LEN: usize = 24;

/// Reserved crew handles that cannot be claimed by any agent pane (S26).
pub const RESERVED_HANDLES: [&str; 5] = ["@you", "@all", "@user", "@system", "@aqro"];

/// Validation errors for agent display names and `@handles` (S26).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub enum IdentityError {
    EmptyName,
    NameTooLong { max: usize, actual: usize },
    InvalidNameChar(char),
    NameNeedsAlphanumeric,
    EmptyHandle,
    MissingAtPrefix,
    HandleTooLong { max: usize, actual: usize },
    InvalidHandleStart(char),
    InvalidHandleChar(char),
    ReservedHandle(String),
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdentityError::EmptyName => write!(f, "Name cannot be empty"),
            IdentityError::NameTooLong { max, actual } => {
                write!(f, "Name must be at most {max} characters (got {actual})")
            }
            IdentityError::InvalidNameChar(ch) => {
                write!(f, "Name contains unsupported character '{ch}'")
            }
            IdentityError::NameNeedsAlphanumeric => {
                write!(f, "Name must contain at least one letter or digit")
            }
            IdentityError::EmptyHandle => write!(f, "Handle cannot be empty"),
            IdentityError::MissingAtPrefix => write!(f, "Handle must start with '@'"),
            IdentityError::HandleTooLong { max, actual } => {
                write!(f, "Handle must be at most {max} characters after '@' (got {actual})")
            }
            IdentityError::InvalidHandleStart(ch) => {
                write!(f, "Handle must start with a lowercase letter or digit after '@', got '{ch}'")
            }
            IdentityError::InvalidHandleChar(ch) => {
                write!(f, "Handle contains invalid character '{ch}' (allowed: a-z, 0-9, _, -)")
            }
            IdentityError::ReservedHandle(h) => {
                write!(f, "Handle '{h}' is reserved")
            }
        }
    }
}

impl std::error::Error for IdentityError {}

/// Returns `true` if `handle` matches one of the reserved system/crew handles (case-insensitive).
pub fn is_reserved_handle(handle: &str) -> bool {
    let normalized = handle.trim().to_ascii_lowercase();
    RESERVED_HANDLES.contains(&normalized.as_str())
}

/// Validates a display name against S26 (`[\p{L}\p{N} _.-]{1,32}`), trimming outer whitespace.
#[allow(dead_code)]
pub fn validate_name(name: &str) -> Result<String, IdentityError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(IdentityError::EmptyName);
    }
    let char_len = trimmed.chars().count();
    if char_len > MAX_NAME_LEN {
        return Err(IdentityError::NameTooLong {
            max: MAX_NAME_LEN,
            actual: char_len,
        });
    }
    let mut has_alnum = false;
    for ch in trimmed.chars() {
        if ch.is_alphanumeric() {
            has_alnum = true;
        } else if !matches!(ch, ' ' | '_' | '.' | '-') {
            return Err(IdentityError::InvalidNameChar(ch));
        }
    }
    if !has_alnum {
        return Err(IdentityError::NameNeedsAlphanumeric);
    }
    Ok(trimmed.to_string())
}

/// Validates a `@handle` against S26 (`@[a-z0-9][a-z0-9_-]{0,23}`) and reserved handles.
#[allow(dead_code)]
pub fn validate_handle(handle: &str) -> Result<String, IdentityError> {
    let trimmed = handle.trim();
    if trimmed.is_empty() {
        return Err(IdentityError::EmptyHandle);
    }
    let Some(body) = trimmed.strip_prefix('@') else {
        return Err(IdentityError::MissingAtPrefix);
    };
    if body.is_empty() {
        return Err(IdentityError::EmptyHandle);
    }
    let char_len = body.chars().count();
    if char_len > MAX_HANDLE_BODY_LEN {
        return Err(IdentityError::HandleTooLong {
            max: MAX_HANDLE_BODY_LEN,
            actual: char_len,
        });
    }
    let mut chars = body.chars();
    if let Some(first) = chars.next() {
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return Err(IdentityError::InvalidHandleStart(first));
        }
    }
    for ch in chars {
        if !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-') {
            return Err(IdentityError::InvalidHandleChar(ch));
        }
    }
    if is_reserved_handle(trimmed) {
        return Err(IdentityError::ReservedHandle(trimmed.to_string()));
    }
    Ok(trimmed.to_string())
}

/// Converts a display name into a valid, non-reserved `@handle` (e.g. `"Code Reviewer"` -> `"@code-reviewer"`).
pub fn handle_from_name(name: &str) -> String {
    let body = slugify_handle_body(name);
    let candidate = format!("@{body}");
    if is_reserved_handle(&candidate) {
        let mut stem = body;
        let suffix = "-1";
        let max_stem = MAX_HANDLE_BODY_LEN - suffix.len();
        if stem.len() > max_stem {
            stem.truncate(max_stem);
            stem = stem.trim_end_matches(['-', '_']).to_string();
        }
        format!("@{stem}{suffix}")
    } else {
        candidate
    }
}

/// Ensures `handle` is unique against `existing` handles and `RESERVED_HANDLES`,
/// appending `-2`, `-3`, ... as needed (e.g. `"@builder"` -> `"@builder-2"`).
#[allow(dead_code)]
pub fn ensure_unique<I, S>(handle: &str, existing: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw_body = handle.trim().strip_prefix('@').unwrap_or(handle.trim());
    let base_body = slugify_handle_body(raw_body);

    let taken: HashSet<String> = existing
        .into_iter()
        .map(|s| normalize_handle_key(s.as_ref()))
        .filter(|s| !s.is_empty())
        .collect();

    let first_candidate = format!("@{base_body}");
    if !is_taken(&first_candidate, &taken) {
        return first_candidate;
    }

    for n in 2usize.. {
        let suffix = format!("-{n}");
        let max_stem = MAX_HANDLE_BODY_LEN.saturating_sub(suffix.len());
        let stem = truncate_stem(&base_body, max_stem);
        let candidate = format!("@{stem}{suffix}");
        if !is_taken(&candidate, &taken) {
            return candidate;
        }
    }

    unreachable!("unbounded integer range always yields a unique handle")
}

/// Canonical base display name prefix for auto-naming spawned panes of `agent`.
pub fn agent_auto_base_name(agent: AgentType) -> &'static str {
    match agent {
        AgentType::Agy => "AGY",
        AgentType::Claude => "Claude",
        AgentType::OpenCode => "OpenCode",
        AgentType::Hermes => "Hermes",
        AgentType::Codex => "Codex",
        AgentType::Gemini => "Gemini",
        AgentType::Aider => "Aider",
        AgentType::Custom => "System Shell",
    }
}

/// Collects all existing display names (lowercased) and `@handles` across every workspace.
pub fn collect_workspace_identities(
    workspaces: &[Workspace],
    exclude_pane_id: Option<&str>,
) -> (HashSet<String>, HashSet<String>) {
    let mut names = HashSet::new();
    let mut handles = HashSet::new();
    for ws in workspaces {
        for (pid, pane) in &ws.panes {
            if exclude_pane_id == Some(pid.as_str()) {
                continue;
            }
            if let Some(title) = pane.custom_title.as_deref() {
                let t = title.trim();
                if !t.is_empty() {
                    names.insert(t.to_lowercase());
                }
            }
            if let Some(alias) = pane.role_alias.as_deref() {
                let key = normalize_handle_key(alias);
                if !key.is_empty() {
                    handles.insert(key);
                }
            }
        }
    }
    (names, handles)
}

/// Generates the next unique `"<Agent> <n>"` display name and `@handle` (e.g. `"Claude 2"`, `"@claude-2"`).
pub fn auto_identity_for_agent(
    agent: AgentType,
    existing_names: &HashSet<String>,
    existing_handles: &HashSet<String>,
) -> (String, String) {
    let base = agent_auto_base_name(agent);
    for n in 1usize.. {
        let name = format!("{base} {n}");
        let handle = handle_from_name(&name);
        if !existing_names.contains(&name.to_lowercase())
            && !existing_handles.contains(&handle)
            && !is_reserved_handle(&handle)
        {
            return (name, handle);
        }
    }
    unreachable!("unbounded integer range always yields an unused auto-identity")
}

/// Generates a unique auto-identity (`(display_name, handle)`) across all workspaces.
pub fn auto_identity_for_workspaces(agent: AgentType, workspaces: &[Workspace]) -> (String, String) {
    let (names, handles) = collect_workspace_identities(workspaces, None);
    auto_identity_for_agent(agent, &names, &handles)
}

/// Resolves an optional user-provided display name into a `(display_name, unique_handle)` pair,
/// falling back to `auto_identity_for_workspaces` when `custom_name` is `None` or blank.
pub fn resolve_spawn_identity(
    workspaces: &[Workspace],
    agent: AgentType,
    custom_name: Option<&str>,
) -> Result<(String, String), IdentityError> {
    match custom_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let name = validate_name(raw)?;
            let (_, existing_handles) = collect_workspace_identities(workspaces, None);
            let handle = ensure_unique(&handle_from_name(&name), &existing_handles);
            Ok((name, handle))
        }
        None => Ok(auto_identity_for_workspaces(agent, workspaces)),
    }
}

/// Validates and prepares a pane rename `(display_name, unique_handle)` across all workspaces.
pub fn validate_and_prepare_rename(
    workspaces: &[Workspace],
    pane_id: &str,
    raw_name: &str,
    raw_handle: &str,
    handle_edited: bool,
) -> Result<(String, String), String> {
    let name = validate_name(raw_name).map_err(|e| e.to_string())?;
    let (_, other_handles) = collect_workspace_identities(workspaces, Some(pane_id));
    if handle_edited {
        let handle = validate_handle(raw_handle).map_err(|e| e.to_string())?;
        if other_handles.contains(&handle.to_ascii_lowercase()) {
            return Err(format!("Handle '{handle}' is already used by another pane"));
        }
        Ok((name, handle))
    } else {
        let base = handle_from_name(&name);
        let handle = ensure_unique(&base, &other_handles);
        Ok((name, handle))
    }
}

/// Normalizes a stored `role_alias` for display with a single leading `@`.
pub fn normalize_handle_display(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.starts_with('@') {
        Some(trimmed.to_string())
    } else {
        Some(format!("@{trimmed}"))
    }
}

/// Returns a pane's human display name, falling back to its agent display name.
pub fn pane_display_name(pane: &PaneState) -> &str {
    pane.custom_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pane.agent.display_name())
}

/// Returns `"Display Name (@handle)"` when a handle is present, or `"Display Name"` otherwise.
pub fn pane_display_with_handle(pane: &PaneState) -> String {
    let name = pane_display_name(pane);
    match pane
        .role_alias
        .as_deref()
        .and_then(normalize_handle_display)
    {
        Some(handle) if handle != name => format!("{name} ({handle})"),
        _ => name.to_string(),
    }
}

/// Returns `true` if CLI args already contain `-n`, `--name`, or `--name=...`.
pub fn claude_has_name_flag(args: &[String]) -> bool {
    args.iter().any(|a| {
        a == "-n" || a == "--name" || a.starts_with("--name=") || a.starts_with("-n=")
    })
}

/// Appends `--name <display_name>` for fresh Claude launches when user args don't already pass `-n`/`--name`.
pub fn claude_launch_args_with_name(
    agent: AgentType,
    base_args: &[String],
    display_name: &str,
) -> Vec<String> {
    let mut out = base_args.to_vec();
    let trimmed = display_name.trim();
    if agent == AgentType::Claude && !trimmed.is_empty() && !claude_has_name_flag(base_args) {
        out.push("--name".to_string());
        out.push(trimmed.to_string());
    }
    out
}

/// Assigns the next round-robin `color_idx` from the theme crew palette and advances `cursor`.
pub fn next_color_idx(cursor: &mut u8) -> u8 {
    let len = CREW_PALETTE_LEN as u8;
    let idx = *cursor % len;
    *cursor = (idx + 1) % len;
    idx
}

/// Computes the starting round-robin `color_idx` cursor when restoring persisted workspaces.
pub fn resume_color_cursor(workspaces: &[Workspace]) -> u8 {
    let len = CREW_PALETTE_LEN as u8;
    let mut count = 0usize;
    let mut max_next: Option<u8> = None;
    for ws in workspaces {
        for pane in ws.panes.values() {
            count += 1;
            if let Some(c) = pane.color_idx {
                let next = ((c % len) + 1) % len;
                max_next = Some(match max_next {
                    Some(prev) => prev.max(next),
                    None => next,
                });
            }
        }
    }
    if count == 0 {
        0
    } else {
        let count_mod = (count % CREW_PALETTE_LEN) as u8;
        match max_next {
            Some(next) if count < CREW_PALETTE_LEN => count_mod.max(next) % len,
            _ => count_mod,
        }
    }
}

#[allow(dead_code)]
fn is_taken(candidate: &str, taken: &HashSet<String>) -> bool {
    is_reserved_handle(candidate) || taken.contains(candidate)
}

fn normalize_handle_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with('@') {
        trimmed
    } else {
        format!("@{trimmed}")
    }
}

#[allow(dead_code)]
fn truncate_stem(base_body: &str, max_stem: usize) -> &str {
    let capped = if base_body.len() > max_stem {
        &base_body[..max_stem]
    } else {
        base_body
    };
    let trimmed = capped.trim_end_matches(['-', '_']);
    if trimmed.is_empty() {
        let fallback = "agent";
        &fallback[..fallback.len().min(max_stem)]
    } else {
        trimmed
    }
}

fn slugify_handle_body(input: &str) -> String {
    let mut slug = String::with_capacity(input.len().min(MAX_HANDLE_BODY_LEN));
    for ch in input.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            slug.push(ch);
        } else if ch.is_ascii_uppercase() {
            slug.push(ch.to_ascii_lowercase());
        } else if ch == '_' {
            if !slug.is_empty() {
                slug.push('_');
            }
        } else if let Some(folded) = fold_latin_char(ch) {
            slug.push_str(folded);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }

    let trimmed = slug.trim_matches(['-', '_']);
    if trimmed.is_empty() {
        return "agent".to_string();
    }

    let mut capped = if trimmed.len() > MAX_HANDLE_BODY_LEN {
        trimmed[..MAX_HANDLE_BODY_LEN].to_string()
    } else {
        trimmed.to_string()
    };
    while capped.ends_with('-') || capped.ends_with('_') {
        capped.pop();
    }
    if capped.is_empty() {
        "agent".to_string()
    } else {
        capped
    }
}

fn fold_latin_char(ch: char) -> Option<&'static str> {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => Some("a"),
        'æ' | 'Æ' => Some("ae"),
        'ç' | 'Ç' | 'č' | 'Č' | 'ć' | 'Ć' => Some("c"),
        'ď' | 'Ď' | 'đ' | 'Đ' => Some("d"),
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ė' | 'Ę' => {
            Some("e")
        }
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' | 'Į' => Some("i"),
        'ł' | 'Ł' => Some("l"),
        'ñ' | 'ń' | 'Ñ' | 'Ń' => Some("n"),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' => {
            Some("o")
        }
        'œ' | 'Œ' => Some("oe"),
        'ř' | 'Ř' => Some("r"),
        'š' | 'ś' | 'Š' | 'Ś' => Some("s"),
        'ß' => Some("ss"),
        'ť' | 'Ť' => Some("t"),
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' | 'Ů' => Some("u"),
        'ý' | 'ÿ' | 'Ý' | 'Ÿ' => Some("y"),
        'ž' | 'ź' | 'ż' | 'Ž' | 'Ź' | 'Ż' => Some("z"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ExecutionPolicy, PaneLifecycle, PaneRect, PaneState};
    use std::collections::HashMap;

    fn test_pane(id: &str, agent: AgentType, name: Option<&str>, handle: Option<&str>, color_idx: Option<u8>) -> PaneState {
        PaneState {
            id: id.to_string(),
            session_id: String::new(),
            agent,
            title: agent.short_badge().to_string(),
            profile_id: None,
            profile_alias: None,
            worktree_branch: None,
            cwd: ".".to_string(),
            args: Vec::new(),
            is_maximized: false,
            is_floating: false,
            floating_rect: PaneRect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 300.0,
            },
            z_index: 100,
            font_size: 13.0,
            lifecycle: PaneLifecycle::Live,
            policy: ExecutionPolicy::Guarded,
            base_branch: None,
            role_alias: handle.map(str::to_string),
            custom_title: name.map(str::to_string),
            color_idx,
            native: None,
            last_active_at: None,
        }
    }

    #[test]
    fn validate_name_table() {
        let cases: &[(&str, Result<&str, IdentityError>)] = &[
            ("Builder", Ok("Builder")),
            ("Code Reviewer", Ok("Code Reviewer")),
            ("  Builder 2  ", Ok("Builder 2")),
            ("A", Ok("A")),
            ("agent_v1.2-beta", Ok("agent_v1.2-beta")),
            // 32-char boundary (exactly 32 ASCII / Unicode chars)
            ("12345678901234567890123456789012", Ok("12345678901234567890123456789012")),
            ("123456789012345678901234567890123", Err(IdentityError::NameTooLong { max: 32, actual: 33 })),
            // Unicode names (letters & digits in UTF-8)
            ("Café Reviewer", Ok("Café Reviewer")),
            ("Über-Dev 2", Ok("Über-Dev 2")),
            ("建築家", Ok("建築家")),
            ("Агент 1", Ok("Агент 1")),
            ("Δέλτα_9", Ok("Δέλτα_9")),
            // 32 Unicode multi-byte chars must count chars, not bytes
            ("éééééééééééééééééééééééééééééééé", Ok("éééééééééééééééééééééééééééééééé")),
            ("ééééééééééééééééééééééééééééééééé", Err(IdentityError::NameTooLong { max: 32, actual: 33 })),
            // Empty / blank / punctuation-only
            ("", Err(IdentityError::EmptyName)),
            ("   ", Err(IdentityError::EmptyName)),
            ("\t\n", Err(IdentityError::EmptyName)),
            ("...", Err(IdentityError::NameNeedsAlphanumeric)),
            ("---", Err(IdentityError::NameNeedsAlphanumeric)),
            // Disallowed characters (S26: injection / symbols / emoji / control)
            ("bad\nname", Err(IdentityError::InvalidNameChar('\n'))),
            ("bad\0name", Err(IdentityError::InvalidNameChar('\0'))),
            ("rm;whoami", Err(IdentityError::InvalidNameChar(';'))),
            ("a|b", Err(IdentityError::InvalidNameChar('|'))),
            ("a&b", Err(IdentityError::InvalidNameChar('&'))),
            ("$(calc)", Err(IdentityError::InvalidNameChar('$'))),
            ("@builder", Err(IdentityError::InvalidNameChar('@'))),
            ("a/b", Err(IdentityError::InvalidNameChar('/'))),
            ("a\\b", Err(IdentityError::InvalidNameChar('\\'))),
            ("Bot 🤖", Err(IdentityError::InvalidNameChar('🤖'))),
        ];

        for (input, expected) in cases {
            let actual = validate_name(input);
            match expected {
                Ok(exp) => assert_eq!(actual.as_deref(), Ok(*exp), "input={input:?}"),
                Err(exp_err) => assert_eq!(actual.as_ref(), Err(exp_err), "input={input:?}"),
            }
        }
    }

    #[test]
    fn validate_handle_table_and_reserved_handles() {
        let cases: &[(&str, Result<&str, IdentityError>)] = &[
            ("@a", Ok("@a")),
            ("@0", Ok("@0")),
            ("@builder", Ok("@builder")),
            ("@code-reviewer", Ok("@code-reviewer")),
            ("@claude-2", Ok("@claude-2")),
            ("@qa_agent_1", Ok("@qa_agent_1")),
            ("@abcdefghijklmnopqrstuvwx", Ok("@abcdefghijklmnopqrstuvwx")), // 24-char body
            ("@abcdefghijklmnopqrstuvwxy", Err(IdentityError::HandleTooLong { max: 24, actual: 25 })),
            ("", Err(IdentityError::EmptyHandle)),
            ("   ", Err(IdentityError::EmptyHandle)),
            ("@", Err(IdentityError::EmptyHandle)),
            ("builder", Err(IdentityError::MissingAtPrefix)),
            ("@-builder", Err(IdentityError::InvalidHandleStart('-'))),
            ("@_builder", Err(IdentityError::InvalidHandleStart('_'))),
            ("@Builder", Err(IdentityError::InvalidHandleStart('B'))),
            ("@builderA", Err(IdentityError::InvalidHandleChar('A'))),
            ("@code.rev", Err(IdentityError::InvalidHandleChar('.'))),
            ("@code rev", Err(IdentityError::InvalidHandleChar(' '))),
            ("@café", Err(IdentityError::InvalidHandleChar('é'))),
            ("@a;b", Err(IdentityError::InvalidHandleChar(';'))),
            // S26 reserved handles
            ("@you", Err(IdentityError::ReservedHandle("@you".to_string()))),
            ("@all", Err(IdentityError::ReservedHandle("@all".to_string()))),
            ("@user", Err(IdentityError::ReservedHandle("@user".to_string()))),
            ("@system", Err(IdentityError::ReservedHandle("@system".to_string()))),
            ("@aqro", Err(IdentityError::ReservedHandle("@aqro".to_string()))),
        ];

        for (input, expected) in cases {
            let actual = validate_handle(input);
            match expected {
                Ok(exp) => assert_eq!(actual.as_deref(), Ok(*exp), "input={input:?}"),
                Err(exp_err) => assert_eq!(actual.as_ref(), Err(exp_err), "input={input:?}"),
            }
        }

        for reserved in RESERVED_HANDLES {
            assert!(is_reserved_handle(reserved), "{reserved} must be reserved");
            assert!(
                is_reserved_handle(&reserved.to_uppercase()),
                "case-insensitive check for {reserved}"
            );
        }
    }

    #[test]
    fn handle_from_name_table_and_unicode() {
        let cases: &[(&str, &str)] = &[
            ("Code Reviewer", "@code-reviewer"),
            ("Claude 2", "@claude-2"),
            ("Builder", "@builder"),
            ("  ___Code   Reviewer---  ", "@code-reviewer"),
            ("My_Agent.v1", "@my_agent-v1"),
            ("Café Crème", "@cafe-creme"),
            ("Über Straße", "@uber-strasse"),
            ("建築家", "@agent"),
            ("Агент", "@agent"),
            ("---", "@agent"),
            ("", "@agent"),
            ("Very Long Agent Name Exceeding Limit", "@very-long-agent-name-exc"),
            // Reserved names never produce reserved handles
            ("You", "@you-1"),
            ("All", "@all-1"),
            ("User", "@user-1"),
            ("System", "@system-1"),
            ("Aqro", "@aqro-1"),
        ];

        for (name, expected_handle) in cases {
            let got = handle_from_name(name);
            assert_eq!(got, *expected_handle, "name={name:?}");
            assert!(
                validate_handle(&got).is_ok(),
                "handle_from_name({name:?}) = {got:?} must always pass validate_handle"
            );
        }
    }

    #[test]
    fn ensure_unique_table() {
        let cases: &[(&str, &[&str], &str)] = &[
            ("@builder", &[], "@builder"),
            ("@builder", &["@architect"], "@builder"),
            ("@builder", &["@builder"], "@builder-2"),
            ("@builder", &["@BUILDER"], "@builder-2"),
            ("@builder", &["@builder", "@builder-2"], "@builder-3"),
            ("@builder", &["@builder", "@builder-2", "@builder-3"], "@builder-4"),
            // Reserved handles always disambiguated even with empty existing list
            ("@you", &[], "@you-2"),
            ("@all", &[], "@all-2"),
            ("@user", &[], "@user-2"),
            ("@system", &[], "@system-2"),
            ("@aqro", &["@aqro-2"], "@aqro-3"),
            // 24-char handle colliding must stay <= 24 body chars
            (
                "@abcdefghijklmnopqrstuvwx",
                &["@abcdefghijklmnopqrstuvwx"],
                "@abcdefghijklmnopqrstuv-2",
            ),
        ];

        for (handle, existing, expected) in cases {
            let got = ensure_unique(handle, *existing);
            assert_eq!(got, *expected, "handle={handle:?}, existing={existing:?}");
            assert!(
                validate_handle(&got).is_ok(),
                "ensure_unique result {got:?} must pass validate_handle"
            );
        }
    }

    #[test]
    fn auto_identity_is_unique_across_all_workspaces() {
        let mut ws1_panes = HashMap::new();
        ws1_panes.insert(
            "pane-1".to_string(),
            test_pane("pane-1", AgentType::Claude, Some("Claude 1"), Some("@claude-1"), Some(0)),
        );
        ws1_panes.insert(
            "pane-2".to_string(),
            test_pane("pane-2", AgentType::Agy, Some("Reviewer"), Some("@claude-2"), Some(1)),
        );

        let mut ws2_panes = HashMap::new();
        ws2_panes.insert(
            "pane-3".to_string(),
            test_pane("pane-3", AgentType::Claude, Some("Claude 3"), Some("@claude-3"), Some(2)),
        );

        let workspaces = vec![
            Workspace {
                id: "ws-1".to_string(),
                name: "1: Main".to_string(),
                layout: None,
                panes: ws1_panes,
                active_pane_id: Some("pane-1".to_string()),
            },
            Workspace {
                id: "ws-2".to_string(),
                name: "2: Backend".to_string(),
                layout: None,
                panes: ws2_panes,
                active_pane_id: Some("pane-3".to_string()),
            },
        ];

        // @claude-1 (ws-1), @claude-2 (manual handle in ws-1), Claude 3/@claude-3 (ws-2) are all taken
        let (name, handle) = auto_identity_for_workspaces(AgentType::Claude, &workspaces);
        assert_eq!(name, "Claude 4");
        assert_eq!(handle, "@claude-4");

        // Fresh agent type starts at 1
        let (codex_name, codex_handle) = auto_identity_for_workspaces(AgentType::Codex, &workspaces);
        assert_eq!(codex_name, "Codex 1");
        assert_eq!(codex_handle, "@codex-1");
    }

    #[test]
    fn round_robin_color_idx_cycles_and_resumes() {
        let mut cursor = 0u8;
        let seq: Vec<u8> = (0..11).map(|_| next_color_idx(&mut cursor)).collect();
        assert_eq!(seq, vec![0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2]);

        // Legacy workspace with color_idx=None on 2 panes resumes at 2
        let mut panes = HashMap::new();
        panes.insert("p1".to_string(), test_pane("p1", AgentType::Claude, Some("Claude 1"), Some("@claude-1"), None));
        panes.insert("p2".to_string(), test_pane("p2", AgentType::Agy, Some("AGY 1"), Some("@agy-1"), None));
        let ws = vec![Workspace {
            id: "ws-1".to_string(),
            name: "1: Main".to_string(),
            layout: None,
            panes,
            active_pane_id: None,
        }];
        assert_eq!(resume_color_cursor(&ws), 2);
    }

    #[test]
    fn claude_fresh_launch_injects_name_unless_already_present() {
        let base = vec!["--model".to_string(), "sonnet".to_string()];
        assert_eq!(
            claude_launch_args_with_name(AgentType::Claude, &base, "Builder"),
            vec!["--model", "sonnet", "--name", "Builder"]
        );

        let with_short = vec!["-n".to_string(), "Custom".to_string()];
        assert_eq!(
            claude_launch_args_with_name(AgentType::Claude, &with_short, "Builder"),
            vec!["-n", "Custom"]
        );

        let with_long = vec!["--name".to_string(), "Custom".to_string()];
        assert_eq!(
            claude_launch_args_with_name(AgentType::Claude, &with_long, "Builder"),
            vec!["--name", "Custom"]
        );

        let with_eq = vec!["--name=Custom".to_string()];
        assert_eq!(
            claude_launch_args_with_name(AgentType::Claude, &with_eq, "Builder"),
            vec!["--name=Custom"]
        );

        assert_eq!(
            claude_launch_args_with_name(AgentType::Agy, &base, "Builder"),
            vec!["--model", "sonnet"]
        );
    }

    #[test]
    fn validate_and_prepare_rename_enforces_s26_and_uniqueness() {
        let mut panes = HashMap::new();
        panes.insert(
            "p1".to_string(),
            test_pane("p1", AgentType::Claude, Some("Builder"), Some("@builder"), Some(0)),
        );
        panes.insert(
            "p2".to_string(),
            test_pane("p2", AgentType::Agy, Some("AGY 1"), Some("@agy-1"), Some(1)),
        );
        let workspaces = vec![Workspace {
            id: "ws-1".to_string(),
            name: "1: Main".to_string(),
            layout: None,
            panes,
            active_pane_id: None,
        }];

        // Auto-follow disambiguates when another pane already owns @builder
        let ok_auto = validate_and_prepare_rename(&workspaces, "p2", "Builder", "@builder", false)
            .expect("auto-follow rename should disambiguate handle");
        assert_eq!(ok_auto, ("Builder".to_string(), "@builder-2".to_string()));

        // Manually claiming an already-taken handle is rejected
        let dup_err = validate_and_prepare_rename(&workspaces, "p2", "Reviewer", "@builder", true)
            .expect_err("duplicate manual handle must fail");
        assert!(dup_err.contains("already used"));

        // Reserved handles are rejected (S26)
        for reserved in RESERVED_HANDLES {
            assert!(
                validate_and_prepare_rename(&workspaces, "p2", "Reviewer", reserved, true).is_err(),
                "reserved handle {reserved} must be refused"
            );
        }

        // Keeping own handle succeeds
        let own_ok = validate_and_prepare_rename(&workspaces, "p1", "Builder Pro", "@builder", true)
            .expect("pane keeping its own handle should succeed");
        assert_eq!(own_ok, ("Builder Pro".to_string(), "@builder".to_string()));
    }
}
