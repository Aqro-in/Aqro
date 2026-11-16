use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, RwLock};

use crate::managers::{apply_no_window, system32_exe};
use crate::types::{AgentInfo, AgentType};

#[derive(Clone)]
pub struct AgentDetector {
    cache: Arc<RwLock<Vec<AgentInfo>>>,
}

impl AgentDetector {
    pub fn new() -> Self {
        let initial = default_agent_list();
        let detector = Self {
            cache: Arc::new(RwLock::new(initial)),
        };
        detector.refresh_async();
        detector
    }

    pub fn list(&self) -> Vec<AgentInfo> {
        self.cache
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| default_agent_list())
    }

    #[allow(dead_code)]
    pub fn is_detected(&self, agent: AgentType) -> bool {
        if agent == AgentType::Custom {
            return true;
        }
        self.list()
            .into_iter()
            .any(|a| a.id == agent && a.detected)
    }

    pub fn refresh_async(&self) {
        let cache = Arc::clone(&self.cache);
        std::thread::spawn(move || {
            let probed = probe_all_agents();
            if let Ok(mut guard) = cache.write() {
                *guard = probed;
            }
        });
    }
}

fn default_agent_list() -> Vec<AgentInfo> {
    AgentType::ALL_AGENTS
        .iter()
        .map(|&agent| {
            let bin = resolve_binary_path(agent.as_str());
            AgentInfo {
                id: agent,
                name: agent.display_name().to_string(),
                command: agent.as_str().to_string(),
                detected: bin.is_some(),
                binary_path: bin,
                version: None,
                description: agent.description().to_string(),
                supports_profiles: true,
            }
        })
        .collect()
}

fn probe_all_agents() -> Vec<AgentInfo> {
    AgentType::ALL_AGENTS
        .iter()
        .map(|&agent| {
            let cmd_name = agent.as_str();
            let bin = resolve_binary_path(cmd_name);
            let detected = bin.is_some();
            let version = bin.as_deref().map(|b| probe_version(b, agent));
            AgentInfo {
                id: agent,
                name: agent.display_name().to_string(),
                command: cmd_name.to_string(),
                binary_path: bin,
                detected,
                version,
                description: agent.description().to_string(),
                supports_profiles: true,
            }
        })
        .collect()
}

/// Securely resolves agent CLI binaries, rejecting empty/relative PATH segments (CWD hijacking protection)
pub fn resolve_binary_path(command_name: &str) -> Option<String> {
    if command_name.contains(['/', '\\', ':']) {
        return None;
    }

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&path_var) {
            // Security: Ignore empty or relative PATH entries (e.g. `.` or `bin`) to prevent CWD binary hijacking
            if !p.as_os_str().is_empty() && p.is_absolute() {
                search_dirs.push(p);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(home) = dirs::home_dir() {
            let local_app = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Local"));
            let roaming_app = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"));

            search_dirs.push(local_app.join("agy").join("bin"));
            search_dirs.push(home.join(".gemini").join("antigravity-cli").join("bin"));
            search_dirs.push(local_app.join("hermes").join("hermes-agent").join("bin"));
            search_dirs.push(local_app.join("hermes").join("bin"));
            search_dirs.push(roaming_app.join("npm"));
            search_dirs.push(home.join(".local").join("bin"));
            search_dirs.push(home.join(".cargo").join("bin"));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            search_dirs.push(home.join(".local").join("bin"));
            search_dirs.push(home.join(".cargo").join("bin"));
        }
        search_dirs.push(PathBuf::from("/usr/local/bin"));
        search_dirs.push(PathBuf::from("/opt/homebrew/bin"));
    }

    // Never match extensionless shims on Windows
    #[cfg(target_os = "windows")]
    let extensions = [".exe", ".cmd", ".bat", ".ps1"];
    #[cfg(not(target_os = "windows"))]
    let extensions = [""];

    for dir in search_dirs {
        if !dir.is_absolute() {
            continue;
        }
        for ext in extensions {
            let candidate = dir.join(format!("{command_name}{ext}"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
    }

    None
}

fn probe_version(binary_path: &str, agent: AgentType) -> String {
    let flag = if agent == AgentType::Agy {
        "--help"
    } else {
        "--version"
    };

    let lower = binary_path.to_lowercase();
    let mut cmd = if cfg!(target_os = "windows") && (lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        let mut c = Command::new(system32_exe("cmd.exe"));
        c.args(["/d", "/s", "/c", &format!("\"\"{binary_path}\" {flag}\"")]);
        c
    } else if cfg!(target_os = "windows") && lower.ends_with(".ps1") {
        let mut c = Command::new(system32_exe("powershell.exe"));
        c.args(["-NoProfile", "-File", binary_path, flag]);
        c
    } else {
        let mut c = Command::new(binary_path);
        c.arg(flag);
        c
    };

    apply_no_window(&mut cmd);

    match cmd.output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let first = text.lines().next().unwrap_or("").trim();
            if !first.is_empty() && first.len() < 72 {
                first.to_string()
            } else {
                "detected".to_string()
            }
        }
        Err(_) => "installed".to_string(),
    }
}
