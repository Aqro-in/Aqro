use chrono::Utc;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file, sanitize_slug};
use crate::types::{AgentType, Profile};

/// Dangerous system environment keys that custom profile env entries may never override
const BLOCKED_ENV_KEYS: &[&str] = &[
    "PATH",
    "SYSTEMROOT",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "NODE_OPTIONS",
    "RUSTC_WRAPPER",
];

pub struct ProfileManager {
    profiles_file: PathBuf,
    profiles_base_dir: PathBuf,
    profiles: Vec<Profile>,
}

impl ProfileManager {
    pub fn new() -> Self {
        let home = aqro_home();
        let profiles_file = home.join("profiles.json");
        let profiles_base_dir = home.join("profiles");
        let _ = fs::create_dir_all(&profiles_base_dir);

        let mut mgr = Self {
            profiles_file,
            profiles_base_dir,
            profiles: Vec::new(),
        };
        mgr.load();
        mgr
    }

    fn load(&mut self) {
        if self.profiles_file.exists() {
            if let Ok(raw) = fs::read_to_string(&self.profiles_file) {
                match serde_json::from_str::<Vec<Profile>>(&raw) {
                    Ok(parsed) => {
                        self.profiles = parsed;
                    }
                    Err(_) => {
                        backup_corrupt_file(&self.profiles_file);
                    }
                }
            }
        }
        if self.profiles.is_empty() {
            self.seed_defaults();
        }
    }

    fn seed_defaults(&mut self) {
        let defs = [
            ("default", "Default Workspace Profile", "Standard Antigravity account profile", true),
            ("work", "Work / Enterprise", "Isolated credentials for company / enterprise repos", false),
            ("personal", "Personal / OSS", "Isolated personal account and experimentation", false),
        ];

        for (alias, name, desc, is_def) in defs {
            let p = self.build_profile(
                AgentType::Agy,
                alias,
                name,
                desc,
                HashMap::new(),
                is_def,
            );
            self.profiles.push(p);
        }
        self.save();
    }

    fn build_profile(
        &self,
        agent: AgentType,
        alias: &str,
        name: &str,
        description: &str,
        env: HashMap<String, String>,
        is_default: bool,
    ) -> Profile {
        let safe_alias = sanitize_slug(alias);
        let dir = self.profiles_base_dir.join(agent.as_str()).join(&safe_alias);
        let _ = fs::create_dir_all(&dir);
        let now = Utc::now().to_rfc3339();
        Profile {
            id: format!("{}-{}-{}", agent.as_str(), safe_alias, uuid::Uuid::new_v4().simple()),
            agent,
            alias: safe_alias,
            name: name.to_string(),
            description: description.to_string(),
            storage_path: dir.to_string_lossy().to_string(),
            env,
            default_model: None,
            default_args: Vec::new(),
            is_default,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.profiles) {
            let _ = atomic_write(&self.profiles_file, json.as_bytes());
        }
    }

    pub fn list(&self, agent_filter: Option<AgentType>) -> Vec<Profile> {
        match agent_filter {
            Some(a) => self.profiles.iter().filter(|p| p.agent == a).cloned().collect(),
            None => self.profiles.clone(),
        }
    }

    pub fn get(&self, id_or_alias: &str) -> Option<Profile> {
        self.profiles
            .iter()
            .find(|p| p.id == id_or_alias || p.alias == id_or_alias)
            .cloned()
    }

    pub fn default_for(&self, agent: AgentType) -> Option<Profile> {
        let list = self.list(Some(agent));
        list.iter()
            .find(|p| p.is_default)
            .or_else(|| list.first())
            .cloned()
    }

    pub fn create(
        &mut self,
        agent: AgentType,
        alias: &str,
        name: &str,
        description: &str,
        env: HashMap<String, String>,
    ) -> Result<Profile, String> {
        let safe_alias = sanitize_slug(alias);
        if self
            .profiles
            .iter()
            .any(|p| p.agent == agent && p.alias == safe_alias)
        {
            return Err(format!(
                "Profile alias '{}' already exists for {}",
                safe_alias,
                agent.display_name()
            ));
        }

        let mut filtered_env = HashMap::new();
        for (k, v) in env {
            let key = k.trim();
            if key.is_empty()
                || key.contains('=')
                || key.contains('\0')
                || v.contains('\0')
                || BLOCKED_ENV_KEYS
                    .iter()
                    .any(|b| b.eq_ignore_ascii_case(key))
            {
                return Err(format!("Environment variable '{key}' is restricted for security"));
            }
            filtered_env.insert(key.to_string(), v);
        }

        let is_first = !self.profiles.iter().any(|p| p.agent == agent);
        let profile = self.build_profile(
            agent,
            &safe_alias,
            if name.trim().is_empty() {
                &safe_alias
            } else {
                name.trim()
            },
            description.trim(),
            filtered_env,
            is_first,
        );
        self.profiles.push(profile.clone());
        self.save();
        Ok(profile)
    }

    pub fn set_default(&mut self, id: &str) {
        let target_agent = self.profiles.iter().find(|p| p.id == id).map(|p| p.agent);
        if let Some(agent) = target_agent {
            for p in &mut self.profiles {
                if p.agent == agent {
                    p.is_default = p.id == id;
                }
            }
            self.save();
        }
    }

    pub fn delete(&mut self, id: &str) -> bool {
        if let Some(idx) = self.profiles.iter().position(|p| p.id == id) {
            let removed = self.profiles.remove(idx);
            self.save();
            let path = PathBuf::from(&removed.storage_path);
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if meta.file_type().is_symlink() {
                    return true;
                }
            }
            if let (Ok(canon_base), Ok(canon_target)) = (
                self.profiles_base_dir.canonicalize(),
                path.canonicalize(),
            ) {
                if canon_target.starts_with(&canon_base) && canon_target != canon_base {
                    let _ = fs::remove_dir_all(canon_target);
                }
            }
            true
        } else {
            false
        }
    }

    pub fn scoped_env(&self, profile_id: Option<&str>) -> HashMap<String, String> {
        let mut env: HashMap<String, String> = std::env::vars().collect();
        set_env_ci(&mut env, "TERM", "xterm-256color");
        set_env_ci(&mut env, "COLORTERM", "truecolor");

        let Some(pid) = profile_id else {
            return env;
        };
        let Some(profile) = self.get(pid) else {
            return env;
        };

        // Ensure storage_path strictly resides under ~/.aqro/profiles
        let storage = self
            .profiles_base_dir
            .join(profile.agent.as_str())
            .join(sanitize_slug(&profile.alias));
        let _ = fs::create_dir_all(&storage);

        if let Some(real_home) = dirs::home_dir() {
            let gitconfig = real_home.join(".gitconfig");
            if gitconfig.exists() && !has_env_ci(&env, "GIT_CONFIG_GLOBAL") {
                set_env_ci(
                    &mut env,
                    "GIT_CONFIG_GLOBAL",
                    &gitconfig.to_string_lossy(),
                );
            }

            let cargo_home = real_home.join(".cargo");
            if cargo_home.exists() && !has_env_ci(&env, "CARGO_HOME") {
                set_env_ci(&mut env, "CARGO_HOME", &cargo_home.to_string_lossy());
            }

            let rustup_home = real_home.join(".rustup");
            if rustup_home.exists() && !has_env_ci(&env, "RUSTUP_HOME") {
                set_env_ci(&mut env, "RUSTUP_HOME", &rustup_home.to_string_lossy());
            }

            let npmrc = real_home.join(".npmrc");
            if npmrc.exists() && !has_env_ci(&env, "NPM_CONFIG_USERCONFIG") {
                set_env_ci(&mut env, "NPM_CONFIG_USERCONFIG", &npmrc.to_string_lossy());
            }

            let real_ssh = real_home.join(".ssh");
            if real_ssh.is_dir() {
                let target_ssh = storage.join(".ssh");
                let _ = fs::create_dir_all(&target_ssh);
                for fname in ["config", "known_hosts"] {
                    let src = real_ssh.join(fname);
                    let dst = target_ssh.join(fname);
                    if src.is_file() && !dst.exists() {
                        let _ = fs::copy(&src, &dst);
                    }
                }
            }
        }

        // Isolate XDG / Claude config dirs inside profile folder as well
        let xdg_cfg = storage.join(".config");
        let _ = fs::create_dir_all(&xdg_cfg);
        set_env_ci(&mut env, "XDG_CONFIG_HOME", &xdg_cfg.to_string_lossy());
        if profile.agent == AgentType::Claude {
            let claude_cfg = storage.join(".claude");
            let _ = fs::create_dir_all(&claude_cfg);
            set_env_ci(&mut env, "CLAUDE_CONFIG_DIR", &claude_cfg.to_string_lossy());
        }

        let storage_str = storage.to_string_lossy().to_string();
        set_env_ci(&mut env, "USERPROFILE", &storage_str);
        set_env_ci(&mut env, "HOME", &storage_str);
        set_env_ci(&mut env, "AQRO_PROFILE", &profile.alias);
        set_env_ci(&mut env, "AQRO_AGENT", profile.agent.as_str());

        for (k, v) in &profile.env {
            if !BLOCKED_ENV_KEYS.iter().any(|b| b.eq_ignore_ascii_case(k)) {
                set_env_ci(&mut env, k, v);
            }
        }

        env
    }
}

fn has_env_ci(env: &HashMap<String, String>, key: &str) -> bool {
    env.keys().any(|k| k.eq_ignore_ascii_case(key))
}

fn set_env_ci(env: &mut HashMap<String, String>, key: &str, val: &str) {
    let existing: Vec<String> = env
        .keys()
        .filter(|k| k.eq_ignore_ascii_case(key))
        .cloned()
        .collect();
    for k in existing {
        env.remove(&k);
    }
    env.insert(key.to_string(), val.to_string());
}
