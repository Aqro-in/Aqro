use chrono::Utc;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file};
#[cfg(target_os = "windows")]
use crate::managers::system32_exe;
use crate::types::{AgentType, Project};

pub struct ProjectManager {
    projects_file: PathBuf,
    projects: Vec<Project>,
}

impl ProjectManager {
    pub fn new() -> Self {
        Self::with_dir(aqro_home())
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        let projects_file = dir.join("projects.json");
        let mut mgr = Self {
            projects_file,
            projects: Vec::new(),
        };
        mgr.load();
        mgr
    }

    fn load(&mut self) {
        if self.projects_file.exists() {
            match fs::read(&self.projects_file) {
                Ok(bytes) => {
                    if let Ok(raw) = std::str::from_utf8(&bytes) {
                        if let Ok(parsed) = serde_json::from_str::<Vec<Project>>(raw) {
                            self.projects = parsed;
                            return;
                        }
                    }
                    backup_corrupt_file(&self.projects_file);
                }
                Err(_) => {
                    // Transient read error: avoid overwriting existing projects.json
                    return;
                }
            }
        }

        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let name = cwd
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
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

    pub fn find_by_path(&self, path: &str) -> Option<Project> {
        let norm_target = normalize_key(path);
        self.projects
            .iter()
            .find(|p| normalize_key(&p.path) == norm_target)
            .cloned()
    }

    pub fn register(
        &mut self,
        name: Option<&str>,
        path: &str,
        default_agent: AgentType,
        active_skills: Vec<String>,
    ) -> Project {
        let clean_path = clean_display_path(path);
        let norm_target = normalize_key(&clean_path);
        let inferred_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                Path::new(&clean_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| {
                if clean_path.is_empty() {
                    "Project".to_string()
                } else {
                    clean_path.clone()
                }
            });

        let now = Utc::now().to_rfc3339();

        if let Some(existing) = self
            .projects
            .iter_mut()
            .find(|p| normalize_key(&p.path) == norm_target)
        {
            existing.name = inferred_name;
            existing.path = clean_path;
            existing.default_agent = default_agent;
            existing.active_skills = active_skills;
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
    pub fn reveal_in_explorer(target_path: &str) -> Result<(), String> {
        let trimmed = target_path.trim();
        if trimmed.is_empty() {
            return Err("Path is empty".to_string());
        }
        let p = Path::new(trimmed);
        if !p.exists() {
            return Err(format!("Path does not exist: {trimmed}"));
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let sys_root = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let explorer = sys_root.join("explorer.exe");
            let bin = if explorer.is_file() {
                explorer.to_string_lossy().to_string()
            } else {
                system32_exe("explorer.exe")
            };
            let abs = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
            let mut win_path = abs.to_string_lossy().replace('/', "\\");
            if let Some(stripped) = win_path.strip_prefix(r"\\?\UNC\") {
                win_path = format!(r"\\{stripped}");
            } else if let Some(stripped) = win_path.strip_prefix(r"\\?\") {
                win_path = stripped.to_string();
            }
            if win_path.contains(['"', '\0', '\r', '\n']) {
                return Err("Invalid characters in target path".to_string());
            }
            let mut cmd = Command::new(bin);
            if p.is_file() {
                cmd.raw_arg(format!("/select,\"{win_path}\""));
            } else {
                cmd.arg(&win_path);
            }
            cmd.spawn()
                .map(|_| ())
                .map_err(|e| format!("Failed to open Explorer: {e}"))
        }
        #[cfg(target_os = "macos")]
        {
            let mut cmd = Command::new("/usr/bin/open");
            if p.is_file() {
                cmd.arg("-R");
            }
            cmd.arg(p)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Failed to open Finder: {e}"))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let open_target = if p.is_file() {
                p.parent().unwrap_or(p)
            } else {
                p
            };
            Command::new("xdg-open")
                .arg(open_target)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Failed to open file manager: {e}"))
        }
    }
}

impl Default for ProjectManager {
    fn default() -> Self {
        Self::new()
    }
}

pub fn normalize_key(path: &str) -> String {
    let mut s = path.trim().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/UNC/") {
        s = format!("//{rest}");
    } else if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }

    let is_unc = s.starts_with("//") && !s.starts_with("///");
    let rest = if is_unc { &s[2..] } else { s.as_str() };
    let mut collapsed = String::with_capacity(s.len());
    if is_unc {
        collapsed.push_str("//");
    }
    let mut prev_slash = false;
    for ch in rest.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            prev_slash = false;
            collapsed.push(ch);
        }
    }

    while collapsed.ends_with('/') {
        let b = collapsed.as_bytes();
        if b.len() == 1 {
            break;
        }
        if b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' {
            break;
        }
        collapsed.pop();
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        collapsed.to_lowercase()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        collapsed
    }
}

fn clean_display_path(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    while s.ends_with(['\\', '/']) {
        let bytes = s.as_bytes();
        if bytes.len() == 1 {
            break;
        }
        if bytes.len() == 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            break;
        }
        s.pop();
    }
    s
}

fn normalize_path_display(p: &Path) -> String {
    clean_display_path(&p.to_string_lossy())
}
