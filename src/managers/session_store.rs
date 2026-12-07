use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file, sanitize_slug};
use crate::types::{AgentType, Workspace, WorkspaceMode};

pub const SESSION_STATE_VERSION: u32 = 1;
pub const MAX_SNAPSHOT_LINES: usize = 2000;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedStudioState {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub mode: WorkspaceMode,
    #[serde(default)]
    pub active_workspace_id: String,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub id_counter: u64,
    #[serde(default)]
    pub saved_at: i64,
}

pub struct SessionStore {
    home_dir: PathBuf,
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionStore {
    pub fn new() -> Self {
        Self::with_dir(aqro_home())
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self { home_dir: dir }
    }

    fn state_path(&self) -> PathBuf {
        self.home_dir.join("session_state.json")
    }

    fn snapshots_dir(&self) -> PathBuf {
        self.home_dir.join("snapshots")
    }

    fn snapshot_path(&self, pane_id: &str) -> PathBuf {
        self.snapshots_dir().join(snapshot_filename(pane_id))
    }

    pub fn save_state(&self, state: &PersistedStudioState) -> Result<(), String> {
        let json = serde_json::to_string_pretty(state)
            .map_err(|e| format!("Failed serializing session state: {e}"))?;
        atomic_write(&self.state_path(), json.as_bytes())?;

        let active_pane_ids: Vec<String> = state
            .workspaces
            .iter()
            .flat_map(|ws| ws.panes.keys().cloned())
            .collect();
        self.prune_stale_snapshots(&active_pane_ids);
        Ok(())
    }

    pub fn load_state(&self) -> Option<PersistedStudioState> {
        let path = self.state_path();
        if !path.exists() {
            return None;
        }
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(_) => return None,
        };
        match std::str::from_utf8(&bytes)
            .ok()
            .and_then(|raw| serde_json::from_str::<PersistedStudioState>(raw).ok())
        {
            Some(parsed) => Some(parsed),
            None => {
                backup_corrupt_file(&path);
                None
            }
        }
    }

    pub fn save_pane_snapshot(&self, pane_id: &str, lines: &[String]) {
        let start = lines.len().saturating_sub(MAX_SNAPSHOT_LINES);
        let normalized: Vec<String> = lines[start..]
            .iter()
            .map(|l| l.replace('\r', "").replace('\n', " "))
            .collect();
        let payload = normalized.join("\n");
        let _ = atomic_write(&self.snapshot_path(pane_id), payload.as_bytes());
    }

    pub fn load_pane_snapshot(&self, pane_id: &str) -> Vec<String> {
        let path = self.snapshot_path(pane_id);
        let Ok(raw) = fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
        if lines.len() > MAX_SNAPSHOT_LINES {
            lines = lines.split_off(lines.len() - MAX_SNAPSHOT_LINES);
        }
        lines
    }

    pub fn remove_pane_snapshot(&self, pane_id: &str) {
        let path = self.snapshot_path(pane_id);
        if path.is_file() {
            let _ = fs::remove_file(path);
        }
    }

    pub fn prune_stale_snapshots(&self, active_pane_ids: &[String]) -> usize {
        let dir = self.snapshots_dir();
        if !dir.is_dir() {
            return 0;
        }
        let keep_names: HashSet<String> = active_pane_ids
            .iter()
            .map(|id| snapshot_filename(id))
            .collect();

        let Ok(entries) = fs::read_dir(&dir) else {
            return 0;
        };
        let mut removed = 0usize;
        for entry in entries.flatten() {
            let path: PathBuf = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".txt") {
                continue;
            }
            if !keep_names.contains(name) && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

/// Resolves safe native CLI resume arguments for dormant pane resurrection.
pub fn resolve_native_resume_args(agent: AgentType, _cwd: &str) -> Vec<String> {
    match agent {
        AgentType::Claude => vec!["--continue".to_string()],
        AgentType::Codex => vec!["resume".to_string(), "--last".to_string()],
        AgentType::Gemini => vec!["--resume".to_string()],
        AgentType::OpenCode => Vec::new(),
        AgentType::Aider => vec!["--restore-chat-history".to_string()],
        AgentType::Agy | AgentType::Hermes | AgentType::Custom => Vec::new(),
    }
}

fn snapshot_filename(pane_id: &str) -> String {
    let safe = sanitize_slug(pane_id);
    if is_reserved_windows_name(&safe) {
        format!("pane-{safe}.txt")
    } else {
        format!("{safe}.txt")
    }
}

fn is_reserved_windows_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    matches!(
        stem,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ExecutionPolicy, LayoutNode, PaneLifecycle, PaneRect, PaneState, SplitDirection};
    use std::collections::HashMap;
    use std::path::Path;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "aqro_session_store_{prefix}_{}",
                uuid::Uuid::new_v4().simple()
            ));
            let _ = fs::create_dir_all(&dir);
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

    fn sample_pane(id: &str, agent: AgentType) -> PaneState {
        PaneState {
            id: id.to_string(),
            session_id: "runtime-pty-999".to_string(),
            agent,
            title: "AGY".to_string(),
            profile_id: None,
            profile_alias: None,
            worktree_branch: Some("aqro/feat-test".to_string()),
            cwd: "C:\\repo".to_string(),
            args: vec!["--flag".to_string()],
            is_maximized: false,
            is_floating: false,
            floating_rect: PaneRect {
                x: 40.0,
                y: 40.0,
                width: 600.0,
                height: 400.0,
            },
            z_index: 101,
            font_size: 13.0,
            lifecycle: PaneLifecycle::Live,
            policy: ExecutionPolicy::Guarded,
            base_branch: Some("main".to_string()),
            role_alias: Some("@architect".to_string()),
            custom_title: Some("Primary".to_string()),
            color_idx: Some(0),
            native: if agent == AgentType::Claude {
                Some(crate::types::NativeSessionRef {
                    id: "11111111-1111-4111-8111-111111111111".to_string(),
                    exact: true,
                    profile_id: Some("prof-1".to_string()),
                    captured_at: 1_700_000_000,
                })
            } else {
                None
            },
            last_active_at: Some(1_700_000_050),
        }
    }

    #[test]
    fn session_store_round_trip_snapshots_and_stale_pruning() {
        let tmp = TempDirGuard::new("roundtrip");
        let store = SessionStore::with_dir(tmp.path().to_path_buf());

        let mut panes = HashMap::new();
        panes.insert("pane-1".to_string(), sample_pane("pane-1", AgentType::Claude));
        panes.insert("pane-2".to_string(), sample_pane("pane-2", AgentType::Codex));

        let ws = Workspace {
            id: "ws-1".to_string(),
            name: "1: Main".to_string(),
            layout: Some(LayoutNode::Split {
                id: "split-3".to_string(),
                direction: SplitDirection::Horizontal,
                ratio: 0.5,
                first: Box::new(LayoutNode::Pane {
                    id: "node-1".to_string(),
                    pane_id: "pane-1".to_string(),
                }),
                second: Box::new(LayoutNode::Pane {
                    id: "node-2".to_string(),
                    pane_id: "pane-2".to_string(),
                }),
            }),
            panes,
            active_pane_id: Some("pane-2".to_string()),
        };

        // Snapshot capped at MAX_SNAPSHOT_LINES (2000) keeping the tail
        let many_lines: Vec<String> = (0..2500).map(|i| format!("line-{i:04}")).collect();
        store.save_pane_snapshot("pane-1", &many_lines);
        store.save_pane_snapshot("pane-stale", &["old".to_string()]);
        // Sanitized path traversal check
        store.save_pane_snapshot("../escape/pane", &["safe".to_string()]);

        let loaded_snap = store.load_pane_snapshot("pane-1");
        assert_eq!(loaded_snap.len(), MAX_SNAPSHOT_LINES);
        assert_eq!(loaded_snap.first().map(String::as_str), Some("line-0500"));
        assert_eq!(loaded_snap.last().map(String::as_str), Some("line-2499"));

        let state = PersistedStudioState {
            version: SESSION_STATE_VERSION,
            mode: WorkspaceMode::Thread,
            active_workspace_id: "ws-1".to_string(),
            workspaces: vec![ws],
            id_counter: 12,
            saved_at: 1_700_000_000,
        };
        store.save_state(&state).expect("save_state should succeed");

        // Stale snapshots not referenced in state are pruned on save_state
        assert!(store.load_pane_snapshot("pane-stale").is_empty());
        assert!(store.load_pane_snapshot("../escape/pane").is_empty());
        assert_eq!(store.load_pane_snapshot("pane-1").len(), MAX_SNAPSHOT_LINES);

        let restored = store.load_state().expect("load_state should return saved state");
        assert_eq!(restored.version, SESSION_STATE_VERSION);
        assert_eq!(restored.mode, WorkspaceMode::Thread);
        assert_eq!(restored.active_workspace_id, "ws-1");
        assert_eq!(restored.id_counter, 12);
        assert_eq!(restored.workspaces.len(), 1);
        let p1 = &restored.workspaces[0].panes["pane-1"];
        assert!(p1.session_id.is_empty(), "#[serde(skip)] must omit session_id");
        assert_eq!(p1.role_alias.as_deref(), Some("@architect"));
        assert_eq!(p1.custom_title.as_deref(), Some("Primary"));
        assert_eq!(p1.base_branch.as_deref(), Some("main"));
        assert_eq!(
            p1.native.as_ref().map(|n| n.id.as_str()),
            Some("11111111-1111-4111-8111-111111111111")
        );
        assert_eq!(p1.native.as_ref().map(|n| n.exact), Some(true));
        assert_eq!(p1.last_active_at, Some(1_700_000_050));
    }

    #[test]
    fn session_store_corrupt_json_creates_backup_and_returns_none() {
        let tmp = TempDirGuard::new("corrupt");
        let store = SessionStore::with_dir(tmp.path().to_path_buf());
        let path = tmp.path().join("session_state.json");
        fs::write(&path, b"{ not valid json !!!").unwrap();

        assert!(store.load_state().is_none());

        let has_backup = fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("session_state.json.corrupt.")
            });
        assert!(has_backup, "Expected corrupt backup file in temp dir");
    }

    #[test]
    fn native_resume_args_match_all_agents() {
        // Legacy fallback resolver still produces expected args for every agent.
        assert_eq!(
            resolve_native_resume_args(AgentType::Claude, "."),
            vec!["--continue"]
        );
        assert_eq!(
            resolve_native_resume_args(AgentType::Codex, "."),
            vec!["resume", "--last"]
        );
        assert_eq!(
            resolve_native_resume_args(AgentType::Gemini, "."),
            vec!["--resume"]
        );
        assert!(resolve_native_resume_args(AgentType::OpenCode, ".").is_empty());
        assert_eq!(
            resolve_native_resume_args(AgentType::Aider, "."),
            vec!["--restore-chat-history"]
        );
        assert!(resolve_native_resume_args(AgentType::Agy, ".").is_empty());
        assert!(resolve_native_resume_args(AgentType::Hermes, ".").is_empty());
        assert!(resolve_native_resume_args(AgentType::Custom, ".").is_empty());

        // Exact resolver overrides Claude when pane.native is present; others still fall back.
        let mut claude_pane = sample_pane("p-claude", AgentType::Claude);
        claude_pane.args = vec!["--model".to_string(), "sonnet".to_string()];
        assert_eq!(
            crate::crew::native_session::resolve_wake_resume_args(&claude_pane),
            vec![
                "--resume",
                "11111111-1111-4111-8111-111111111111",
                "--model",
                "sonnet"
            ]
        );
        claude_pane.native = None;
        assert_eq!(
            crate::crew::native_session::resolve_wake_resume_args(&claude_pane),
            vec!["--continue", "--model", "sonnet"]
        );

        let mut codex_pane = sample_pane("p-codex", AgentType::Codex);
        codex_pane.args.clear();
        assert_eq!(
            crate::crew::native_session::resolve_wake_resume_args(&codex_pane),
            vec!["resume", "--last"]
        );
        let mut gemini_pane = sample_pane("p-gemini", AgentType::Gemini);
        gemini_pane.args.clear();
        assert_eq!(
            crate::crew::native_session::resolve_wake_resume_args(&gemini_pane),
            vec!["--resume"]
        );
        let mut opencode_pane = sample_pane("p-oc", AgentType::OpenCode);
        opencode_pane.args.clear();
        assert!(crate::crew::native_session::resolve_wake_resume_args(&opencode_pane).is_empty());
        let mut aider_pane = sample_pane("p-aider", AgentType::Aider);
        aider_pane.args.clear();
        assert_eq!(
            crate::crew::native_session::resolve_wake_resume_args(&aider_pane),
            vec!["--restore-chat-history"]
        );
        let mut agy_pane = sample_pane("p-agy", AgentType::Agy);
        agy_pane.args.clear();
        assert!(crate::crew::native_session::resolve_wake_resume_args(&agy_pane).is_empty());
        let mut hermes_pane = sample_pane("p-hermes", AgentType::Hermes);
        hermes_pane.args.clear();
        assert!(crate::crew::native_session::resolve_wake_resume_args(&hermes_pane).is_empty());
        let mut custom_pane = sample_pane("p-custom", AgentType::Custom);
        custom_pane.args.clear();
        assert!(crate::crew::native_session::resolve_wake_resume_args(&custom_pane).is_empty());
    }

    #[test]
    fn legacy_session_state_json_without_native_or_last_active_loads_cleanly() {
        let tmp = TempDirGuard::new("legacy_pre_f2");
        let store = SessionStore::with_dir(tmp.path().to_path_buf());
        let fixture_json = r#"{
  "version": 1,
  "mode": "Code",
  "active_workspace_id": "ws-1",
  "workspaces": [
    {
      "id": "ws-1",
      "name": "1: Main",
      "layout": { "Pane": { "id": "node-1", "pane_id": "pane-1" } },
      "panes": {
        "pane-1": {
          "id": "pane-1",
          "agent": "claude",
          "title": "CLAUDE",
          "profile_id": "prof-work",
          "profile_alias": "work",
          "worktree_branch": null,
          "cwd": "C:\\repo",
          "args": ["--model", "sonnet"],
          "is_maximized": false,
          "is_floating": false,
          "floating_rect": { "x": 90.0, "y": 80.0, "width": 620.0, "height": 400.0 },
          "z_index": 100,
          "font_size": 13.0,
          "lifecycle": { "Dormant": { "last_exit": 0, "snapshot_lines": [] } },
          "policy": "Guarded",
          "base_branch": "main",
          "role_alias": "@builder",
          "custom_title": "Builder",
          "color_idx": 2
        }
      },
      "active_pane_id": "pane-1"
    }
  ],
  "id_counter": 9,
  "saved_at": 1700000100
}"#;
        fs::write(tmp.path().join("session_state.json"), fixture_json).unwrap();

        let restored = store
            .load_state()
            .expect("old-format session_state.json without native/last_active_at must load");
        let p1 = &restored.workspaces[0].panes["pane-1"];
        assert_eq!(p1.custom_title.as_deref(), Some("Builder"));
        assert_eq!(p1.role_alias.as_deref(), Some("@builder"));
        assert_eq!(p1.color_idx, Some(2));
        assert_eq!(p1.native, None);
        assert_eq!(p1.last_active_at, None);
        assert_eq!(
            crate::crew::native_session::resolve_wake_resume_args(p1),
            vec!["--continue", "--model", "sonnet"]
        );
    }

    #[test]
    fn legacy_session_state_json_without_color_idx_loads_cleanly() {
        let tmp = TempDirGuard::new("legacy_json");
        let store = SessionStore::with_dir(tmp.path().to_path_buf());
        let legacy_json = r#"{
  "version": 1,
  "mode": "Code",
  "active_workspace_id": "ws-1",
  "workspaces": [
    {
      "id": "ws-1",
      "name": "1: Main",
      "layout": { "Pane": { "id": "node-1", "pane_id": "pane-1" } },
      "panes": {
        "pane-1": {
          "id": "pane-1",
          "agent": "claude",
          "title": "CLAUDE",
          "profile_id": null,
          "profile_alias": null,
          "worktree_branch": null,
          "cwd": "C:\\repo",
          "args": [],
          "is_maximized": false,
          "is_floating": false,
          "floating_rect": { "x": 90.0, "y": 80.0, "width": 620.0, "height": 400.0 },
          "z_index": 100,
          "font_size": 13.0
        }
      },
      "active_pane_id": "pane-1"
    }
  ],
  "id_counter": 5,
  "saved_at": 1700000000
}"#;
        fs::write(tmp.path().join("session_state.json"), legacy_json).unwrap();

        let restored = store
            .load_state()
            .expect("legacy session_state.json without color_idx must load");
        let p1 = &restored.workspaces[0].panes["pane-1"];
        assert_eq!(p1.color_idx, None);
        assert_eq!(p1.custom_title, None);
        assert_eq!(p1.role_alias, None);

        let mut wm = crate::tiling::WorkspaceManager::from_persisted(restored);
        let p2 = wm.insert_pane_into_workspace(
            None,
            "s-2".into(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            "C:\\repo".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let pane2 = &wm.active().panes[&p2];
        assert_eq!(pane2.custom_title.as_deref(), Some("Claude 1"));
        assert_eq!(pane2.role_alias.as_deref(), Some("@claude-1"));
        assert_eq!(pane2.color_idx, Some(1));
    }
}
