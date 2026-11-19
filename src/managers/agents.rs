use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::managers::{apply_no_window, system32_exe};
use crate::types::{AgentInfo, AgentType};

#[derive(Clone)]
pub struct AgentDetector {
    cache: Arc<RwLock<Vec<AgentInfo>>>,
    refreshing: Arc<AtomicBool>,
}

struct RefreshGuard(Arc<AtomicBool>);
impl Drop for RefreshGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl AgentDetector {
    pub fn new() -> Self {
        let initial = default_agent_list();
        let detector = Self {
            cache: Arc::new(RwLock::new(initial.clone())),
            refreshing: Arc::new(AtomicBool::new(false)),
        };
        detector.probe_initial_versions_async(initial);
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

    /// Probes version strings once for the paths already discovered by `default_agent_list()`
    /// so startup avoids a redundant second PATH filesystem scan.
    fn probe_initial_versions_async(&self, mut snapshot: Vec<AgentInfo>) {
        if self
            .refreshing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let cache = Arc::clone(&self.cache);
        let refreshing = Arc::clone(&self.refreshing);
        std::thread::spawn(move || {
            let _guard = RefreshGuard(refreshing);
            for info in &mut snapshot {
                if let Some(ref bin) = info.binary_path {
                    info.version = Some(probe_version(bin, info.id));
                }
            }
            if let Ok(mut guard) = cache.write() {
                *guard = snapshot;
            }
        });
    }

    pub fn refresh_async(&self) {
        if self
            .refreshing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let cache = Arc::clone(&self.cache);
        let refreshing = Arc::clone(&self.refreshing);
        std::thread::spawn(move || {
            let _guard = RefreshGuard(refreshing);
            let probed = probe_all_agents();
            if let Ok(mut guard) = cache.write() {
                *guard = probed;
            }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliAgentSpec {
    pub agent: AgentType,
    pub command: &'static str,
    pub version_flag: &'static str,
    pub supports_profiles: bool,
}

pub fn agent_spec(agent: AgentType) -> CliAgentSpec {
    match agent {
        AgentType::Agy => CliAgentSpec {
            agent,
            command: "agy",
            version_flag: "--help",
            supports_profiles: true,
        },
        AgentType::Claude => CliAgentSpec {
            agent,
            command: "claude",
            version_flag: "--version",
            supports_profiles: true,
        },
        AgentType::OpenCode => CliAgentSpec {
            agent,
            command: "opencode",
            version_flag: "--version",
            supports_profiles: true,
        },
        AgentType::Hermes => CliAgentSpec {
            agent,
            command: "hermes",
            version_flag: "--version",
            supports_profiles: true,
        },
        AgentType::Codex => CliAgentSpec {
            agent,
            command: "codex",
            version_flag: "--version",
            supports_profiles: true,
        },
        AgentType::Gemini => CliAgentSpec {
            agent,
            command: "gemini",
            version_flag: "--version",
            supports_profiles: true,
        },
        AgentType::Aider => CliAgentSpec {
            agent,
            command: "aider",
            version_flag: "--version",
            supports_profiles: true,
        },
        AgentType::Custom => CliAgentSpec {
            agent,
            command: "custom",
            version_flag: "",
            supports_profiles: false,
        },
    }
}

fn default_agent_list() -> Vec<AgentInfo> {
    AgentType::ALL_AGENTS
        .iter()
        .map(|&agent| {
            let spec = agent_spec(agent);
            let bin = resolve_binary_path(spec.command);
            AgentInfo {
                id: agent,
                name: agent.display_name().to_string(),
                command: spec.command.to_string(),
                detected: bin.is_some(),
                binary_path: bin,
                version: None,
                description: agent.description().to_string(),
                supports_profiles: spec.supports_profiles,
            }
        })
        .collect()
}

fn probe_all_agents() -> Vec<AgentInfo> {
    AgentType::ALL_AGENTS
        .iter()
        .map(|&agent| {
            let spec = agent_spec(agent);
            let bin = resolve_binary_path(spec.command);
            let detected = bin.is_some();
            let version = bin.as_deref().map(|b| probe_version(b, agent));
            AgentInfo {
                id: agent,
                name: agent.display_name().to_string(),
                command: spec.command.to_string(),
                binary_path: bin,
                detected,
                version,
                description: agent.description().to_string(),
                supports_profiles: spec.supports_profiles,
            }
        })
        .collect()
}

fn push_unique_abs_dir(out: &mut Vec<PathBuf>, dir: PathBuf) {
    if dir.is_absolute() && !out.iter().any(|existing| existing == &dir) {
        out.push(dir);
    }
}

fn collect_standard_search_dirs() -> Vec<PathBuf> {
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&path_var) {
            // Security: Ignore empty or relative PATH entries (e.g. `.` or `bin`) to prevent CWD binary hijacking
            if !p.as_os_str().is_empty() && p.is_absolute() {
                push_unique_abs_dir(&mut search_dirs, p);
            }
        }
    }

    if let Some(cargo_home) = std::env::var_os("CARGO_HOME").map(PathBuf::from) {
        push_unique_abs_dir(&mut search_dirs, cargo_home.join("bin"));
    }
    if let Some(npm_prefix) = std::env::var_os("NPM_CONFIG_PREFIX").map(PathBuf::from) {
        #[cfg(target_os = "windows")]
        push_unique_abs_dir(&mut search_dirs, npm_prefix.clone());
        push_unique_abs_dir(&mut search_dirs, npm_prefix.join("bin"));
    }
    if let Some(pipx_bin) = std::env::var_os("PIPX_BIN_DIR").map(PathBuf::from) {
        push_unique_abs_dir(&mut search_dirs, pipx_bin);
    }
    if let Some(uv_bin) = std::env::var_os("UV_TOOL_BIN_DIR").map(PathBuf::from) {
        push_unique_abs_dir(&mut search_dirs, uv_bin);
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

            // Agent-specific user install directories
            push_unique_abs_dir(&mut search_dirs, local_app.join("agy").join("bin"));
            push_unique_abs_dir(
                &mut search_dirs,
                home.join(".gemini").join("antigravity-cli").join("bin"),
            );
            push_unique_abs_dir(
                &mut search_dirs,
                local_app.join("hermes").join("hermes-agent").join("bin"),
            );
            push_unique_abs_dir(&mut search_dirs, local_app.join("hermes").join("bin"));
            push_unique_abs_dir(&mut search_dirs, local_app.join("codex").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".codex").join("bin"));
            push_unique_abs_dir(&mut search_dirs, local_app.join("gemini").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".gemini").join("bin"));

            // Standard npm / pnpm / volta / scoop directories
            push_unique_abs_dir(&mut search_dirs, roaming_app.join("npm"));
            push_unique_abs_dir(&mut search_dirs, local_app.join("npm"));
            push_unique_abs_dir(&mut search_dirs, local_app.join("pnpm"));
            push_unique_abs_dir(&mut search_dirs, roaming_app.join("pnpm"));
            push_unique_abs_dir(&mut search_dirs, home.join(".npm-global"));
            push_unique_abs_dir(&mut search_dirs, home.join(".npm-global").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".volta").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join("scoop").join("shims"));

            // Standard pipx / uv / pip / cargo local user directories
            push_unique_abs_dir(&mut search_dirs, home.join(".local").join("bin"));
            push_unique_abs_dir(
                &mut search_dirs,
                home.join(".local")
                    .join("pipx")
                    .join("venvs")
                    .join("aider-chat")
                    .join("Scripts"),
            );
            for py_root in [
                local_app.join("Programs").join("Python"),
                roaming_app.join("Python"),
            ] {
                if let Ok(entries) = std::fs::read_dir(&py_root) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            push_unique_abs_dir(&mut search_dirs, p.join("Scripts"));
                        }
                    }
                }
            }
            push_unique_abs_dir(&mut search_dirs, home.join(".cargo").join("bin"));
            push_unique_abs_dir(&mut search_dirs, local_app.join("Programs"));
            if let Some(prog_files) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
                push_unique_abs_dir(&mut search_dirs, prog_files.join("nodejs"));
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = dirs::home_dir() {
            push_unique_abs_dir(&mut search_dirs, home.join(".local").join("bin"));
            push_unique_abs_dir(
                &mut search_dirs,
                home.join(".local")
                    .join("pipx")
                    .join("venvs")
                    .join("aider-chat")
                    .join("bin"),
            );
            push_unique_abs_dir(&mut search_dirs, home.join(".cargo").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".npm-global").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".local").join("share").join("pnpm"));
            push_unique_abs_dir(&mut search_dirs, home.join(".volta").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".codex").join("bin"));
            push_unique_abs_dir(&mut search_dirs, home.join(".gemini").join("bin"));
            if let Ok(entries) = std::fs::read_dir(home.join("Library").join("Python")) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        push_unique_abs_dir(&mut search_dirs, p.join("bin"));
                    }
                }
            }
        }
        push_unique_abs_dir(&mut search_dirs, PathBuf::from("/opt/homebrew/bin"));
        push_unique_abs_dir(&mut search_dirs, PathBuf::from("/usr/local/bin"));
        push_unique_abs_dir(&mut search_dirs, PathBuf::from("/usr/bin"));
    }

    search_dirs
}

fn resolve_binary_in_dirs(command_name: &str, search_dirs: &[PathBuf]) -> Option<String> {
    if command_name.is_empty() || command_name.contains(['/', '\\', ':']) {
        return None;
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

/// Securely resolves agent CLI binaries, rejecting empty/relative PATH segments (CWD hijacking protection)
pub fn resolve_binary_path(command_name: &str) -> Option<String> {
    if command_name.is_empty() || command_name.contains(['/', '\\', ':']) {
        return None;
    }
    let search_dirs = collect_standard_search_dirs();
    resolve_binary_in_dirs(command_name, &search_dirs)
}

fn is_safe_cmd_path(path: &str) -> bool {
    if path.contains(['&', '|', '<', '>', '^', '%', '!', '"', ';', '\r', '\n', '\0']) {
        return false;
    }
    if !path.contains(' ') && path.contains(['(', ')']) {
        return false;
    }
    true
}

fn strip_ansi_csi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for seq_ch in chars.by_ref() {
                    if ('@'..='~').contains(&seq_ch) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn probe_version(binary_path: &str, agent: AgentType) -> String {
    let flag = agent_spec(agent).version_flag;
    if flag.is_empty() {
        return "detected".to_string();
    }

    let lower = binary_path.to_lowercase();
    let mut cmd = if cfg!(target_os = "windows") && (lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        if !is_safe_cmd_path(binary_path) {
            return "installed".to_string();
        }
        let mut c = Command::new(system32_exe("cmd.exe"));
        c.args(["/D", "/S", "/C", "call", binary_path, flag]);
        c
    } else if cfg!(target_os = "windows") && lower.ends_with(".ps1") {
        let mut c = Command::new(system32_exe("powershell.exe"));
        c.args(["-NoLogo", "-NoProfile", "-File", binary_path, flag]);
        c
    } else {
        let mut c = Command::new(binary_path);
        c.arg(flag);
        c
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    apply_no_window(&mut cmd);

    let Ok(mut child) = cmd.spawn() else {
        return "installed".to_string();
    };

    let stdout_handle = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut captured = Vec::with_capacity(1024);
            let mut buf = [0u8; 1024];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if captured.len() < 8192 {
                    let take = n.min(8192 - captured.len());
                    captured.extend_from_slice(&buf[..take]);
                }
            }
            captured
        })
    });

    let deadline = Instant::now() + Duration::from_millis(2500);
    let mut exited = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                exited = true;
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }

    if !exited {
        if let Some(h) = stdout_handle {
            let _ = h.join();
        }
        return "installed".to_string();
    }

    let bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let cleaned = strip_ansi_csi(&text);
    let first = cleaned
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if !first.is_empty() && first.len() < 72 {
        first.to_string()
    } else {
        "detected".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_binary_rejects_path_separators_and_safe_cmd_checks() {
        assert!(resolve_binary_path("foo/bar").is_none());
        assert!(resolve_binary_path("foo\\bar").is_none());
        assert!(resolve_binary_path("C:cmd").is_none());

        assert!(is_safe_cmd_path(r"C:\Program Files (x86)\nodejs\claude.cmd"));
        assert!(is_safe_cmd_path(r"C:\Users\Alice\AppData\Roaming\npm\agy.cmd"));
        assert!(!is_safe_cmd_path(r"C:\Users\A&B\claude.cmd"));
        assert!(!is_safe_cmd_path(r#"C:\Users\bad"dir\claude.cmd"#));
        assert!(!is_safe_cmd_path(r"C:\Tools(x86)\claude.cmd"));
    }

    #[test]
    fn all_seven_agents_have_first_class_specs_and_commands() {
        assert_eq!(AgentType::ALL_AGENTS.len(), 7);
        assert_eq!(agent_spec(AgentType::Agy).command, "agy");
        assert_eq!(agent_spec(AgentType::Agy).version_flag, "--help");
        assert_eq!(agent_spec(AgentType::Claude).command, "claude");
        assert_eq!(agent_spec(AgentType::Claude).version_flag, "--version");
        assert_eq!(agent_spec(AgentType::OpenCode).command, "opencode");
        assert_eq!(agent_spec(AgentType::Hermes).command, "hermes");
        assert_eq!(agent_spec(AgentType::Codex).command, "codex");
        assert_eq!(agent_spec(AgentType::Codex).version_flag, "--version");
        assert_eq!(agent_spec(AgentType::Gemini).command, "gemini");
        assert_eq!(agent_spec(AgentType::Gemini).version_flag, "--version");
        assert_eq!(agent_spec(AgentType::Aider).command, "aider");
        assert_eq!(agent_spec(AgentType::Aider).version_flag, "--version");
    }

    #[test]
    fn resolve_binary_in_dirs_ignores_relative_and_finds_standard_install_bins() {
        let tmp = std::env::temp_dir().join(format!(
            "aqro_agents_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let npm_dir = tmp.join("npm");
        let pip_dir = tmp.join("Scripts");
        let local_bin = tmp.join(".local").join("bin");
        let _ = std::fs::create_dir_all(&npm_dir);
        let _ = std::fs::create_dir_all(&pip_dir);
        let _ = std::fs::create_dir_all(&local_bin);

        #[cfg(target_os = "windows")]
        let (codex_file, aider_file, gemini_file) = ("codex.cmd", "aider.exe", "gemini.cmd");
        #[cfg(not(target_os = "windows"))]
        let (codex_file, aider_file, gemini_file) = ("codex", "aider", "gemini");

        std::fs::write(npm_dir.join(codex_file), b"stub").unwrap();
        std::fs::write(pip_dir.join(aider_file), b"stub").unwrap();
        std::fs::write(local_bin.join(gemini_file), b"stub").unwrap();

        let dirs = vec![
            PathBuf::from("relative/bad/dir"),
            npm_dir.clone(),
            pip_dir.clone(),
            local_bin.clone(),
        ];

        assert!(resolve_binary_in_dirs("codex", &dirs).is_some());
        assert!(resolve_binary_in_dirs("aider", &dirs).is_some());
        assert!(resolve_binary_in_dirs("gemini", &dirs).is_some());
        assert_eq!(
            strip_ansi_csi("\x1b[32maider 0.82.0\x1b[0m"),
            "aider 0.82.0"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
