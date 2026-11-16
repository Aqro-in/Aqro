use chrono::Utc;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file, system32_exe};
use crate::types::{AgentType, Project};

pub struct ProjectManager {
    projects_file: PathBuf,
    projects: Vec<Project>,
}

impl ProjectManager {
    pub fn new() -> Self {
        let projects_file = aqro_home().join("projects.json");
        let mut mgr = Self {
            projects_file,
            projects: Vec::new(),
        };
        mgr.load();
        mgr
    }

    fn load(&mut self) {
        if self.projects_file.exists() {
            if let Ok(raw) = fs::read_to_string(&self.projects_file) {
                match serde_json::from_str::<Vec<Project>>(&raw) {
                    Ok(parsed) => self.projects = parsed,
                    Err(_) => backup_corrupt_file(&self.projects_file),
                }
            }
        }

        if self.projects.is_empty() {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let name = cwd
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Aqro".to_string());
            self.projects.push(Project {
                id: "proj_default".to_string(),
                name,
                path: normalize_path_display(&cwd),
                active_skills: Vec::new(),
                default_agent: AgentType::Agy,
                default_profile_id: None,
                last_opened: Utc::now().to_rfc3339(),
            });
            self.save();
        }
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.projects) {
            let _ = atomic_write(&self.projects_file, json.as_bytes());
        }
    }

    pub fn list(&self) -> Vec<Project> {
        let mut sorted = self.projects.clone();
        sorted.sort_by(|a, b| b.last_opened.cmp(&a.last_opened));
        sorted
    }

    pub fn register(
        &mut self,
        name: Option<&str>,
        path: &str,
        default_agent: AgentType,
        active_skills: Vec<String>,
    ) -> Project {
        let norm_target = normalize_key(path);
        let clean_path = path.trim_end_matches(['\\', '/']).to_string();
        let inferred_name = name
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .or_else(|| {
                Path::new(&clean_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "Project".to_string());

        let now = Utc::now().to_rfc3339();

        if let Some(existing) = self
            .projects
            .iter_mut()
            .find(|p| normalize_key(&p.path) == norm_target)
        {
            existing.name = inferred_name;
            existing.default_agent = default_agent;
            if !active_skills.is_empty() {
                existing.active_skills = active_skills;
            }
            existing.last_opened = now;
            let out = existing.clone();
            self.save();
            return out;
        }

        let proj = Project {
            id: format!("proj_{}", uuid::Uuid::new_v4().simple()),
            name: inferred_name,
            path: clean_path,
            active_skills,
            default_agent,
            default_profile_id: None,
            last_opened: now,
        };
        self.projects.insert(0, proj.clone());
        self.save();
        proj
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let len_before = self.projects.len();
        self.projects.retain(|p| p.id != id);
        if self.projects.len() != len_before {
            self.save();
            true
        } else {
            false
        }
    }

    /// Safe OS Explorer reveal pinned to trusted system binary with zero shell interpolation
    pub fn reveal_in_explorer(target_path: &str) {
        let p = Path::new(target_path);
        if !p.exists() {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            let sys_root = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let explorer = sys_root.join("explorer.exe");
            let bin = if explorer.is_file() {
                explorer.to_string_lossy().to_string()
            } else {
                system32_exe("explorer.exe")
            };
            let _ = Command::new(bin).arg(p).spawn();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("/usr/bin/open").arg(p).spawn();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let _ = Command::new("xdg-open").arg(p).spawn();
        }
    }
}

pub fn normalize_key(path: &str) -> String {
    path.trim()
        .trim_end_matches(['\\', '/'])
        .replace('\\', "/")
        .to_lowercase()
}

fn normalize_path_display(p: &Path) -> String {
    p.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string()
}
