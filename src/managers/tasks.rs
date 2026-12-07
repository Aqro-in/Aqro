use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file};
use crate::types::{
    default_true, AcceptanceItem, AgentTask, AgentType, ExecutionPolicy, KanbanStatus, TaskPriority,
    ThemePreset,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FrecencyRecord {
    pub count: u32,
    pub last_used_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StartupResume {
    #[default]
    Ask,
    Auto,
    Never,
}

impl StartupResume {
    pub const ALL: [StartupResume; 3] = [
        StartupResume::Ask,
        StartupResume::Auto,
        StartupResume::Never,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            StartupResume::Ask => "Ask",
            StartupResume::Auto => "Auto",
            StartupResume::Never => "Never",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            StartupResume::Ask => "Show Welcome-back dialog when dormant panes exist",
            StartupResume::Auto => "Auto-resume dormant panes on startup",
            StartupResume::Never => "Keep restored panes dormant on startup",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub theme: ThemePreset,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub frecency: HashMap<String, FrecencyRecord>,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub external_editor: String,
    #[serde(default = "default_true")]
    pub restore_sessions: bool,
    #[serde(default)]
    pub default_policy: ExecutionPolicy,
    #[serde(default)]
    pub startup_resume: StartupResume,
    /// Native desktop toast when an agent needs you while Aqro is in the background.
    #[serde(default = "default_true")]
    pub notify_desktop: bool,
    /// Cute chime alongside attention notifications.
    #[serde(default = "default_true")]
    pub notify_sound: bool,
    /// Floating always-on-top status bubble while Aqro is in the background.
    #[serde(default = "default_true")]
    pub notify_bubble: bool,
    /// Also ping when an agent finishes a long turn (not only when it is blocked on input).
    #[serde(default = "default_true")]
    pub notify_on_done: bool,
    /// Last bubble center (physical screen pixels) after the user dragged it.
    #[serde(default)]
    pub bubble_center: Option<[f32; 2]>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreset::default(),
            sidebar_collapsed: false,
            frecency: HashMap::new(),
            reduced_motion: false,
            external_editor: String::new(),
            restore_sessions: true,
            default_policy: ExecutionPolicy::default(),
            startup_resume: StartupResume::Ask,
            notify_desktop: true,
            notify_sound: true,
            notify_bubble: true,
            notify_on_done: true,
            bubble_center: None,
        }
    }
}

pub struct TaskBoardManager {
    tasks_file: PathBuf,
    settings_file: PathBuf,
    pub tasks: Vec<AgentTask>,
    pub settings: AppSettings,
}

impl TaskBoardManager {
    pub fn new() -> Self {
        Self::with_dir(aqro_home())
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        let tasks_file = dir.join("tasks.json");
        let settings_file = dir.join("settings.json");

        let settings = if settings_file.exists() {
            match fs::read(&settings_file) {
                Ok(bytes) => match std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|s| serde_json::from_str::<AppSettings>(s).ok())
                {
                    Some(s) => s,
                    None => {
                        backup_corrupt_file(&settings_file);
                        AppSettings::default()
                    }
                },
                Err(_) => AppSettings::default(),
            }
        } else {
            AppSettings::default()
        };

        let mut mgr = Self {
            tasks_file,
            settings_file,
            tasks: Vec::new(),
            settings,
        };
        mgr.load_tasks();
        mgr
    }

    fn load_tasks(&mut self) {
        if self.tasks_file.exists() {
            match fs::read(&self.tasks_file) {
                Ok(bytes) => {
                    if let Ok(raw) = std::str::from_utf8(&bytes) {
                        if let Ok(parsed) = serde_json::from_str::<Vec<AgentTask>>(raw) {
                            self.tasks = parsed;
                            return;
                        }
                    }
                    backup_corrupt_file(&self.tasks_file);
                }
                Err(_) => {
                    // Transient read error: preserve existing tasks.json without overwriting
                    return;
                }
            }
        }
        self.seed_starter_tasks();
    }

    fn seed_starter_tasks(&mut self) {
        let now = Utc::now().timestamp_millis();
        self.tasks = vec![
            AgentTask {
                id: "task-arch-audit".into(),
                title: "Architecture & Security Hardening".into(),
                brief: "Audit core modules for concurrency bottlenecks, error propagation, and input boundary validation. Summarize findings and apply surgical fixes.".into(),
                status: KanbanStatus::Backlog,
                agent: AgentType::Agy,
                isolate_worktree: true,
                linked_pane_id: None,
                linked_ws_id: None,
                worktree_path: None,
                created_at: now,
                priority: TaskPriority::Normal,
                sort_order: 0.0,
                tags: Vec::new(),
                checklist: Vec::new(),
                worktree_branch: None,
                base_branch: None,
                pr_url: None,
            },
            AgentTask {
                id: "task-test-coverage".into(),
                title: "Expand Unit & Integration Test Suite".into(),
                brief: "Identify untested state transitions, write deterministic unit tests covering happy and edge cases, and verify `cargo test` passes.".into(),
                status: KanbanStatus::Backlog,
                agent: AgentType::Claude,
                isolate_worktree: true,
                linked_pane_id: None,
                linked_ws_id: None,
                worktree_path: None,
                created_at: now - 1000,
                priority: TaskPriority::Normal,
                sort_order: 1.0,
                tags: Vec::new(),
                checklist: Vec::new(),
                worktree_branch: None,
                base_branch: None,
                pr_url: None,
            },
        ];
        self.save_tasks();
    }

    pub fn save_tasks(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.tasks) {
            let _ = atomic_write(&self.tasks_file, json.as_bytes());
        }
    }

    pub fn save_settings(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.settings) {
            let _ = atomic_write(&self.settings_file, json.as_bytes());
        }
    }

    pub fn add_task(
        &mut self,
        title: &str,
        brief: &str,
        agent: AgentType,
        isolate_worktree: bool,
    ) -> AgentTask {
        let min_order = self
            .tasks
            .iter()
            .filter(|t| t.status == KanbanStatus::Backlog)
            .map(|t| t.sort_order)
            .fold(f64::INFINITY, f64::min);
        let sort_order = if min_order.is_finite() {
            min_order - 1.0
        } else {
            0.0
        };
        let t = AgentTask {
            id: format!("task-{}", uuid::Uuid::new_v4().simple()),
            title: title.trim().to_string(),
            brief: brief.trim().to_string(),
            status: KanbanStatus::Backlog,
            agent,
            isolate_worktree,
            linked_pane_id: None,
            linked_ws_id: None,
            worktree_path: None,
            created_at: Utc::now().timestamp_millis(),
            priority: TaskPriority::Normal,
            sort_order,
            tags: Vec::new(),
            checklist: Vec::new(),
            worktree_branch: None,
            base_branch: None,
            pr_url: None,
        };
        self.tasks.insert(0, t.clone());
        self.save_tasks();
        t
    }

    #[allow(dead_code)]
    pub fn update_task(
        &mut self,
        id: &str,
        title: &str,
        brief: &str,
        agent: AgentType,
        isolate_worktree: bool,
    ) -> Option<AgentTask> {
        let updated = {
            let t = self.tasks.iter_mut().find(|t| t.id == id)?;
            t.title = title.trim().to_string();
            t.brief = brief.trim().to_string();
            t.agent = agent;
            t.isolate_worktree = isolate_worktree;
            t.clone()
        };
        self.save_tasks();
        Some(updated)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_task_details(
        &mut self,
        id: &str,
        title: &str,
        brief: &str,
        agent: AgentType,
        isolate_worktree: bool,
        priority: TaskPriority,
        tags: Vec<String>,
        checklist: Vec<AcceptanceItem>,
        base_branch: Option<String>,
    ) -> Option<AgentTask> {
        let updated = {
            let t = self.tasks.iter_mut().find(|t| t.id == id)?;
            t.title = title.trim().to_string();
            t.brief = brief.trim().to_string();
            t.agent = agent;
            t.isolate_worktree = isolate_worktree;
            t.priority = priority;
            t.tags = tags
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            t.checklist = checklist;
            t.base_branch = base_branch
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            t.clone()
        };
        self.save_tasks();
        Some(updated)
    }

    pub fn toggle_checklist_item(&mut self, task_id: &str, idx: usize) {
        let mut changed = false;
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            if let Some(item) = t.checklist.get_mut(idx) {
                item.done = !item.done;
                changed = true;
            }
        }
        if changed {
            self.save_tasks();
        }
    }

    pub fn move_status(&mut self, id: &str, new_status: KanbanStatus) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.status = new_status;
            self.save_tasks();
        }
    }

    pub fn reorder_and_move(&mut self, id: &str, new_status: KanbanStatus, new_order: f64) {
        let safe_order = if new_order.is_finite() { new_order } else { 0.0 };
        let mut found = false;
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.status = new_status;
            t.sort_order = safe_order;
            found = true;
        }
        if found {
            self.tasks
                .sort_by(|a, b| a.sort_order.total_cmp(&b.sort_order));
            self.save_tasks();
        }
    }

    pub fn record_frecency(&mut self, key: &str) {
        let key = key.trim();
        if key.is_empty() {
            return;
        }
        let now_ms = Utc::now().timestamp_millis();
        let entry = self.settings.frecency.entry(key.to_string()).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.last_used_ms = now_ms;
        if self.settings.frecency.len() > 512 {
            let mut keys_by_age: Vec<(String, i64)> = self
                .settings
                .frecency
                .iter()
                .map(|(k, v)| (k.clone(), v.last_used_ms))
                .collect();
            keys_by_age.sort_by_key(|(_, ts)| *ts);
            let to_remove = keys_by_age.len().saturating_sub(512);
            for (old_k, _) in keys_by_age.into_iter().take(to_remove) {
                self.settings.frecency.remove(&old_k);
            }
        }
        self.save_settings();
    }

    #[allow(dead_code)]
    pub fn frecency_bonus(&self, key: &str) -> i32 {
        let Some(rec) = self.settings.frecency.get(key.trim()) else {
            return 0;
        };
        if rec.count == 0 {
            return 0;
        }
        let age_secs = ((Utc::now().timestamp_millis() - rec.last_used_ms).max(0)) / 1000;
        let recency_weight = if age_secs <= 3_600 {
            4.0
        } else if age_secs <= 86_400 {
            2.5
        } else if age_secs <= 604_800 {
            1.5
        } else if age_secs <= 2_592_000 {
            1.0
        } else {
            0.6
        };
        let freq_term = 1.0 + (rec.count.min(500) as f64).ln_1p();
        let raw = (12.0 * freq_term * recency_weight).round() as i32;
        raw.clamp(1, 250)
    }

    pub fn attach_dispatch(
        &mut self,
        id: &str,
        ws_id: String,
        pane_id: String,
        worktree_path: Option<String>,
    ) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.status = KanbanStatus::InProgress;
            t.linked_ws_id = Some(ws_id);
            t.linked_pane_id = Some(pane_id);
            if worktree_path.is_some() {
                t.worktree_path = worktree_path;
            }
            self.save_tasks();
        }
    }

    pub fn delete_task(&mut self, id: &str) {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        if self.tasks.len() != before {
            self.save_tasks();
        }
    }

    pub fn clear_links_for_pane(&mut self, pane_id: &str) {
        let mut changed = false;
        for t in &mut self.tasks {
            if t.linked_pane_id.as_deref() == Some(pane_id) {
                t.linked_pane_id = None;
                t.linked_ws_id = None;
                changed = true;
            }
        }
        if changed {
            self.save_tasks();
        }
    }

    pub fn clear_links_for_workspace(&mut self, ws_id: &str) {
        let mut changed = false;
        for t in &mut self.tasks {
            if t.linked_ws_id.as_deref() == Some(ws_id) {
                t.linked_pane_id = None;
                t.linked_ws_id = None;
                changed = true;
            }
        }
        if changed {
            self.save_tasks();
        }
    }

    pub fn clear_all_runtime_links(&mut self) {
        let mut changed = false;
        for t in &mut self.tasks {
            if t.linked_pane_id.is_some() || t.linked_ws_id.is_some() {
                t.linked_pane_id = None;
                t.linked_ws_id = None;
                changed = true;
            }
        }
        if changed {
            self.save_tasks();
        }
    }
}

impl Default for TaskBoardManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_resume_serde_defaults_to_ask_for_legacy_settings_json() {
        let dir = std::env::temp_dir().join(format!(
            "aqro_tasks_settings_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = r#"{
  "theme": "AqroReserve",
  "sidebarCollapsed": true,
  "restoreSessions": true,
  "defaultPolicy": "Guarded"
}"#;
        std::fs::write(dir.join("settings.json"), legacy).unwrap();

        let mut mgr = TaskBoardManager::with_dir(dir.clone());
        assert_eq!(mgr.settings.startup_resume, StartupResume::Ask);
        assert!(mgr.settings.sidebar_collapsed);

        for mode in StartupResume::ALL {
            mgr.settings.startup_resume = mode;
            mgr.save_settings();
            let reloaded = TaskBoardManager::with_dir(dir.clone());
            assert_eq!(reloaded.settings.startup_resume, mode);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
