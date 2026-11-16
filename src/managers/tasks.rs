use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file};
use crate::types::{AgentTask, AgentType, KanbanStatus, ThemePreset};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub theme: ThemePreset,
    #[serde(default)]
    pub sidebar_collapsed: bool,
}

pub struct TaskBoardManager {
    tasks_file: PathBuf,
    settings_file: PathBuf,
    pub tasks: Vec<AgentTask>,
    pub settings: AppSettings,
}

impl TaskBoardManager {
    pub fn new() -> Self {
        let home = aqro_home();
        let tasks_file = home.join("tasks.json");
        let settings_file = home.join("settings.json");

        let settings = if settings_file.exists() {
            match fs::read_to_string(&settings_file)
                .ok()
                .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            {
                Some(s) => s,
                None => {
                    backup_corrupt_file(&settings_file);
                    AppSettings::default()
                }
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
            if let Ok(raw) = fs::read_to_string(&self.tasks_file) {
                match serde_json::from_str::<Vec<AgentTask>>(&raw) {
                    Ok(parsed) => {
                        self.tasks = parsed;
                        return;
                    }
                    Err(_) => backup_corrupt_file(&self.tasks_file),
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
        };
        self.tasks.insert(0, t.clone());
        self.save_tasks();
        t
    }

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

    pub fn move_status(&mut self, id: &str, new_status: KanbanStatus) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.status = new_status;
            self.save_tasks();
        }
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
        self.tasks.retain(|t| t.id != id);
        self.save_tasks();
    }
}
