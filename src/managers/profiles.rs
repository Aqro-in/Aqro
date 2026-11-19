use chrono::Utc;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file, sanitize_slug};
use crate::types::{AgentType, Profile};

/// Dangerous system, shell, toolchain, and runtime loader environment keys that custom profile env entries may never override
const BLOCKED_ENV_KEYS: &[&str] = &[
    // OS / Shell / Dynamic Linker
    "PATH",
    "SYSTEMROOT",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "PSMODULEPATH",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "LD_AUDIT",
    "LD_DYNAMIC_WEAK",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
    "DYLD_FORCE_FLAT_NAMESPACE",
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "SHELL",
    // Node / Electron
    "NODE_OPTIONS",
    "ELECTRON_RUN_AS_NODE",
    // Rust / Cargo
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTC",
    "CARGO",
    // Git
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_ASKPASS",
    "SSH_ASKPASS",
    "GIT_EXEC_PATH",
    "GIT_EXTERNAL_DIFF",
    "GIT_TEMPLATE_DIR",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    // Python
    "PYTHONSTARTUP",
    "PYTHONPATH",
    "PYTHONHOME",
    // JVM / .NET / Perl / Ruby / OpenSSL
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "DOTNET_STARTUP_HOOKS",
    "CORECLR_PROFILER",
    "CORECLR_PROFILER_PATH",
    "COR_PROFILER",
    "COR_PROFILER_PATH",
    "PERL5OPT",
    "RUBYOPT",
    "OPENSSL_CONF",
    "OPENSSL_ENGINES",
];

const SCRUBBED_CREDENTIAL_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "OPENROUTER_API_KEY",
    "GH_TOKEN",
    "GITHUB_TOKEN",
];

fn is_blocked_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    if BLOCKED_ENV_KEYS.iter().any(|b| *b == upper) {
        return true;
    }
    upper.starts_with("CARGO_TARGET_")
        && (upper.ends_with("_LINKER") || upper.ends_with("_RUNNER"))
}

pub fn is_secret_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    SCRUBBED_CREDENTIAL_KEYS.iter().any(|k| *k == upper)
        || upper.ends_with("_KEY")
        || upper.ends_with("_TOKEN")
        || upper.ends_with("_SECRET")
        || upper.ends_with("_PASSWORD")
        || upper.ends_with("_PAT")
        || upper.starts_with("SECRET_")
}

pub fn validate_cli_arg(arg: &str) -> Result<(), String> {
    if arg.trim().is_empty() {
        return Err("CLI argument cannot be empty".to_string());
    }
    if arg.contains(['&', '|', '<', '>', '^', '%', '!', ';', '$', '`', '\n', '\r', '\0']) {
        return Err(format!(
            "Rejected unsafe shell metacharacter in profile CLI argument: '{arg}'"
        ));
    }
    Ok(())
}

pub fn mask_secret(val: &str) -> String {
    let chars: Vec<char> = val.chars().collect();
    if chars.len() <= 8 {
        "••••••••".to_string()
    } else {
        let prefix: String = chars[..4].iter().collect();
        let suffix: String = chars[chars.len() - 4..].iter().collect();
        format!("{prefix}***{suffix}")
    }
}

fn keyring_service_name(profile_id: &str) -> String {
    format!("aqro.profile.{profile_id}")
}

fn is_valid_env_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains('=')
        && !key.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn is_valid_env_val(val: &str) -> bool {
    !val.contains(['\0', '\r', '\n'])
}

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim().to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub struct ProfileManager {
    profiles_file: PathBuf,
    profiles_base_dir: PathBuf,
    profiles: Vec<Profile>,
    use_keyring: bool,
    memory_secrets: HashMap<(String, String), String>,
}

impl ProfileManager {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_dir_and_keyring(aqro_home(), true)
    }

    #[allow(dead_code)]
    pub fn with_dir(home: PathBuf) -> Self {
        Self::with_dir_and_keyring(home, false)
    }

    pub fn with_dir_and_keyring(home: PathBuf, use_keyring: bool) -> Self {
        Self::init(home, use_keyring)
    }

    fn init(home: PathBuf, use_keyring: bool) -> Self {
        let profiles_file = home.join("profiles.json");
        let profiles_base_dir = home.join("profiles");
        let _ = fs::create_dir_all(&profiles_base_dir);

        let mut mgr = Self {
            profiles_file,
            profiles_base_dir,
            profiles: Vec::new(),
            use_keyring,
            memory_secrets: HashMap::new(),
        };
        mgr.load();
        mgr
    }

    #[allow(dead_code)]
    pub fn uses_keyring(&self) -> bool {
        self.use_keyring
    }

    #[allow(dead_code)]
    pub(crate) fn uses_os_keyring(&self) -> bool {
        self.use_keyring
    }

    fn store_secret(&mut self, profile_id: &str, key: &str, val: &str) -> Result<(), String> {
        if self.use_keyring {
            let entry = keyring::Entry::new(&keyring_service_name(profile_id), key)
                .map_err(|e| format!("Keyring entry error for '{key}': {e}"))?;
            entry
                .set_password(val)
                .map_err(|e| format!("Failed storing secret '{key}' in OS vault: {e}"))?;
        } else {
            self.memory_secrets
                .retain(|(pid, k), _| !(pid == profile_id && k.eq_ignore_ascii_case(key)));
            self.memory_secrets
                .insert((profile_id.to_string(), key.to_string()), val.to_string());
        }
        Ok(())
    }

    pub fn get_secret(&self, profile_id: &str, key: &str) -> Option<String> {
        if self.use_keyring {
            let entry = keyring::Entry::new(&keyring_service_name(profile_id), key).ok()?;
            entry.get_password().ok()
        } else {
            self.memory_secrets
                .iter()
                .find(|((pid, k), _)| pid == profile_id && k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.clone())
        }
    }

    fn delete_secret(&mut self, profile_id: &str, key: &str) {
        if self.use_keyring {
            if let Ok(entry) = keyring::Entry::new(&keyring_service_name(profile_id), key) {
                let _ = entry.delete_credential();
            }
        } else {
            self.memory_secrets
                .retain(|(pid, k), _| !(pid == profile_id && k.eq_ignore_ascii_case(key)));
        }
    }

    fn migrate_legacy_plaintext_secrets(&mut self) {
        let mut changed = false;
        let snapshot: Vec<(String, Vec<(String, String)>)> = self
            .profiles
            .iter()
            .map(|p| {
                let secrets: Vec<(String, String)> = p
                    .env
                    .iter()
                    .filter(|(k, _)| is_secret_env_key(k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                (p.id.clone(), secrets)
            })
            .collect();

        for (pid, secrets) in snapshot {
            for (k, v) in secrets {
                if self.store_secret(&pid, &k, &v).is_ok() {
                    let verified = !self.use_keyring
                        || self.get_secret(&pid, &k).as_deref() == Some(v.as_str());
                    if verified {
                        if let Some(prof) = self.profiles.iter_mut().find(|p| p.id == pid) {
                            prof.env.remove(&k);
                            if !prof.secret_keys.iter().any(|sk| sk.eq_ignore_ascii_case(&k)) {
                                prof.secret_keys.push(k);
                            }
                            changed = true;
                        }
                    }
                }
            }
        }

        if changed {
            self.save();
        }
    }

    fn load(&mut self) {
        if !self.profiles_file.exists() {
            self.seed_defaults();
            return;
        }
        match fs::read(&self.profiles_file) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(raw) => match serde_json::from_str::<Vec<Profile>>(&raw) {
                    Ok(parsed) => {
                        self.profiles = parsed;
                        self.migrate_legacy_plaintext_secrets();
                    }
                    Err(_) => {
                        backup_corrupt_file(&self.profiles_file);
                        self.seed_defaults();
                    }
                },
                Err(_) => {
                    backup_corrupt_file(&self.profiles_file);
                    self.seed_defaults();
                }
            },
            Err(_) => {
                // Do not overwrite profiles.json on transient read/lock error
            }
        }
    }

    fn seed_defaults(&mut self) {
        let defs = [
            (
                "default",
                "Default Workspace Profile",
                "Isolated Antigravity account profile",
                false,
            ),
            (
                "work",
                "Work / Enterprise",
                "Isolated credentials for company / enterprise repos",
                false,
            ),
            (
                "personal",
                "Personal / OSS",
                "Isolated personal account and experimentation",
                false,
            ),
        ];

        for (alias, name, desc, is_def) in defs {
            let p = self.build_profile(
                AgentType::Agy,
                alias,
                name,
                desc,
                HashMap::new(),
                Vec::new(),
                is_def,
            );
            self.profiles.push(p);
        }
        self.save();
    }

    #[allow(clippy::too_many_arguments)]
    fn build_profile(
        &self,
        agent: AgentType,
        alias: &str,
        name: &str,
        description: &str,
        env: HashMap<String, String>,
        secret_keys: Vec<String>,
        is_default: bool,
    ) -> Profile {
        let safe_alias = sanitize_slug(alias);
        let dir = self.profiles_base_dir.join(agent.as_str()).join(&safe_alias);
        let _ = fs::create_dir_all(&dir);
        let now = Utc::now().to_rfc3339();
        Profile {
            id: format!(
                "{}-{}-{}",
                agent.as_str(),
                safe_alias,
                uuid::Uuid::new_v4().simple()
            ),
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
            secret_keys,
            isolate_credentials: true,
        }
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.profiles) {
            let _ = atomic_write(&self.profiles_file, json.as_bytes());
        }
    }

    pub fn list(&self, agent_filter: Option<AgentType>) -> Vec<Profile> {
        match agent_filter {
            Some(a) => self
                .profiles
                .iter()
                .filter(|p| p.agent == a)
                .cloned()
                .collect(),
            None => self.profiles.clone(),
        }
    }

    pub fn get(&self, id_or_alias: &str) -> Option<Profile> {
        self.profiles
            .iter()
            .find(|p| p.id == id_or_alias)
            .or_else(|| self.profiles.iter().find(|p| p.alias == id_or_alias))
            .cloned()
    }

    #[allow(dead_code)]
    pub fn get_for_agent(&self, agent: AgentType, id_or_alias: &str) -> Option<Profile> {
        self.profiles
            .iter()
            .find(|p| p.agent == agent && p.id == id_or_alias)
            .or_else(|| {
                self.profiles
                    .iter()
                    .find(|p| p.agent == agent && p.alias == id_or_alias)
            })
            .cloned()
    }

    pub fn default_for(&self, agent: AgentType) -> Option<Profile> {
        self.profiles
            .iter()
            .find(|p| p.agent == agent && p.is_default)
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
        let trimmed_alias = alias.trim();
        if trimmed_alias.is_empty() || !trimmed_alias.chars().any(|c| c.is_ascii_alphanumeric()) {
            return Err("Profile alias must contain alphanumeric characters".to_string());
        }
        let safe_alias = sanitize_slug(trimmed_alias);
        if is_reserved_windows_name(&safe_alias) {
            return Err(format!(
                "Profile alias '{safe_alias}' is a reserved system device name"
            ));
        }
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

        let mut public_env: HashMap<String, String> = HashMap::new();
        let mut secrets_to_store: Vec<(String, String)> = Vec::new();
        let mut secret_keys: Vec<String> = Vec::new();
        let mut seen_keys: Vec<String> = Vec::new();

        for (k, v) in env {
            let key = k.trim();
            if !is_valid_env_key(key) || !is_valid_env_val(&v) {
                return Err(format!(
                    "Invalid environment variable name or value for '{key}'"
                ));
            }
            if is_blocked_env_key(key) {
                return Err(format!(
                    "Environment variable '{key}' is restricted for security"
                ));
            }
            if seen_keys
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(key))
            {
                return Err(format!(
                    "Duplicate environment variable '{key}' (case-insensitive conflict)"
                ));
            }
            seen_keys.push(key.to_string());
            if is_secret_env_key(key) {
                secret_keys.push(key.to_string());
                secrets_to_store.push((key.to_string(), v));
            } else {
                public_env.insert(key.to_string(), v);
            }
        }

        let profile = self.build_profile(
            agent,
            &safe_alias,
            if name.trim().is_empty() {
                &safe_alias
            } else {
                name.trim()
            },
            description.trim(),
            public_env,
            secret_keys,
            false,
        );
        for (k, v) in secrets_to_store {
            self.store_secret(&profile.id, &k, &v)?;
        }
        self.profiles.push(profile.clone());
        self.save();
        Ok(profile)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        id: &str,
        name: &str,
        env: HashMap<String, String>,
        secret_updates: HashMap<String, String>,
        default_model: Option<String>,
        default_args: Vec<String>,
        isolate_credentials: bool,
    ) -> Result<Profile, String> {
        let idx = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| format!("Profile '{id}' not found"))?;

        let clean_model = default_model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());
        if let Some(ref model) = clean_model {
            validate_cli_arg(model)?;
        }
        let mut clean_args = Vec::with_capacity(default_args.len());
        for arg in default_args {
            validate_cli_arg(&arg)?;
            clean_args.push(arg);
        }

        let mut public_env: HashMap<String, String> = HashMap::new();
        let mut seen_keys: Vec<String> = Vec::new();
        let mut promoted_secrets: Vec<(String, String)> = Vec::new();

        for (k, v) in env {
            let key = k.trim();
            if !is_valid_env_key(key) || !is_valid_env_val(&v) {
                return Err(format!(
                    "Invalid environment variable name or value for '{key}'"
                ));
            }
            if is_blocked_env_key(key) {
                return Err(format!(
                    "Environment variable '{key}' is restricted for security"
                ));
            }
            if seen_keys.iter().any(|ex| ex.eq_ignore_ascii_case(key)) {
                return Err(format!(
                    "Duplicate environment variable '{key}' (case-insensitive conflict)"
                ));
            }
            seen_keys.push(key.to_string());
            if is_secret_env_key(key) {
                promoted_secrets.push((key.to_string(), v));
            } else {
                public_env.insert(key.to_string(), v);
            }
        }

        let mut validated_secret_updates: Vec<(String, String)> = Vec::new();
        let mut seen_secret_updates: Vec<String> = Vec::new();
        for (k, v) in secret_updates {
            let key = k.trim();
            if !is_valid_env_key(key) || !is_valid_env_val(&v) {
                return Err(format!("Invalid secret key or value for '{key}'"));
            }
            if is_blocked_env_key(key) {
                return Err(format!(
                    "Secret variable '{key}' is restricted for security"
                ));
            }
            if seen_keys.iter().any(|ex| ex.eq_ignore_ascii_case(key))
                || seen_secret_updates
                    .iter()
                    .any(|ex| ex.eq_ignore_ascii_case(key))
            {
                return Err(format!(
                    "Duplicate variable '{key}' across env and secrets"
                ));
            }
            seen_secret_updates.push(key.to_string());
            validated_secret_updates.push((key.to_string(), v));
        }

        for (k, v) in promoted_secrets {
            if !seen_secret_updates
                .iter()
                .any(|ex| ex.eq_ignore_ascii_case(&k))
            {
                validated_secret_updates.push((k, v));
            }
        }

        let mut next_secret_keys = self.profiles[idx].secret_keys.clone();
        for (key, val) in validated_secret_updates {
            if val.is_empty() {
                self.delete_secret(id, &key);
                next_secret_keys.retain(|sk| !sk.eq_ignore_ascii_case(&key));
            } else {
                self.store_secret(id, &key, &val)?;
                if let Some(slot) = next_secret_keys
                    .iter_mut()
                    .find(|sk| sk.eq_ignore_ascii_case(&key))
                {
                    *slot = key;
                } else {
                    next_secret_keys.push(key);
                }
            }
        }

        let updated = {
            let prof = &mut self.profiles[idx];
            prof.name = if name.trim().is_empty() {
                prof.alias.clone()
            } else {
                name.trim().to_string()
            };
            prof.env = public_env;
            prof.secret_keys = next_secret_keys;
            prof.default_model = clean_model;
            prof.default_args = clean_args;
            prof.isolate_credentials = isolate_credentials;
            prof.updated_at = Utc::now().to_rfc3339();
            prof.clone()
        };

        self.save();
        Ok(updated)
    }

    pub fn resolved_launch_args(&self, profile_id: Option<&str>) -> Vec<String> {
        let Some(pid) = profile_id else {
            return Vec::new();
        };
        let Some(profile) = self.get(pid) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let has_explicit_model_flag = profile
            .default_args
            .iter()
            .any(|a| a == "--model" || a == "-m" || a.starts_with("--model="));
        if profile.agent != AgentType::Custom && !has_explicit_model_flag {
            if let Some(ref model) = profile.default_model {
                let m = model.trim();
                if !m.is_empty() && validate_cli_arg(m).is_ok() {
                    out.push("--model".to_string());
                    out.push(m.to_string());
                }
            }
        }
        for arg in &profile.default_args {
            if validate_cli_arg(arg).is_ok() {
                out.push(arg.clone());
            }
        }
        out
    }

    /// Returns sorted `(key, redacted_value, is_secret)` entries for dry-run inspection.
    #[allow(dead_code)]
    pub fn inspect_resolved_env_redacted(
        &self,
        profile_id: Option<&str>,
    ) -> Vec<(String, String, bool)> {
        let Some(pid) = profile_id else {
            return Vec::new();
        };
        let Some(profile) = self.get(pid) else {
            return Vec::new();
        };
        let resolved = self.scoped_env(Some(&profile.id));
        let mut rows: Vec<(String, String, bool)> = resolved
            .into_iter()
            .map(|(k, v)| {
                let is_secret = profile
                    .secret_keys
                    .iter()
                    .any(|sk| sk.eq_ignore_ascii_case(&k))
                    || is_secret_env_key(&k);
                let display = if is_secret { mask_secret(&v) } else { v };
                (k, display, is_secret)
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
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

    #[allow(dead_code)]
    pub fn clear_default(&mut self, agent: AgentType) {
        let mut changed = false;
        for p in &mut self.profiles {
            if p.agent == agent && p.is_default {
                p.is_default = false;
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    pub fn delete(&mut self, id: &str) -> bool {
        if let Some(idx) = self.profiles.iter().position(|p| p.id == id) {
            let removed = self.profiles.remove(idx);
            for sk in &removed.secret_keys {
                self.delete_secret(&removed.id, sk);
            }
            if removed.is_default {
                if let Some(next_def) = self
                    .profiles
                    .iter_mut()
                    .find(|p| p.agent == removed.agent)
                {
                    next_def.is_default = true;
                }
            }
            self.save();

            let path = self
                .profiles_base_dir
                .join(removed.agent.as_str())
                .join(sanitize_slug(&removed.alias));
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
        self.scoped_env_with_base(profile_id, std::env::vars().collect())
    }

    pub fn scoped_env_with_base(
        &self,
        profile_id: Option<&str>,
        mut env: HashMap<String, String>,
    ) -> HashMap<String, String> {
        set_env_ci(&mut env, "TERM", "xterm-256color");
        set_env_ci(&mut env, "COLORTERM", "truecolor");

        let Some(pid) = profile_id else {
            return env;
        };
        let Some(profile) = self.get(pid) else {
            return env;
        };

        // Snapshot real home / local appdata BEFORE profile overrides or isolation mutates them
        let real_home = dirs::home_dir();
        let real_local_app = get_env_ci(&env, "LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| real_home.as_ref().map(|h| h.join("AppData").join("Local")));

        if profile.isolate_credentials {
            for cred_key in SCRUBBED_CREDENTIAL_KEYS {
                remove_env_ci(&mut env, cred_key);
            }
        }

        // Apply user-configured custom profile env FIRST so isolation variables cannot be overridden
        for (k, v) in &profile.env {
            let key = k.trim();
            if is_valid_env_key(key) && is_valid_env_val(v) && !is_blocked_env_key(key) {
                set_env_ci(&mut env, key, v);
            }
        }

        // Hydrate vault-stored secrets into the ephemeral child environment
        for sk in &profile.secret_keys {
            let key = sk.trim();
            if is_valid_env_key(key) && !is_blocked_env_key(key) {
                if let Some(secret_val) = self.get_secret(&profile.id, key) {
                    if is_valid_env_val(&secret_val) {
                        set_env_ci(&mut env, key, &secret_val);
                    }
                }
            }
        }

        // Preserve host developer toolchains before switching HOME / USERPROFILE / APPDATA
        if let Some(ref rh) = real_home {
            preserve_if_exists(&mut env, "GIT_CONFIG_GLOBAL", &rh.join(".gitconfig"), false);
            preserve_if_exists(&mut env, "CARGO_HOME", &rh.join(".cargo"), true);
            preserve_if_exists(&mut env, "RUSTUP_HOME", &rh.join(".rustup"), true);
            preserve_if_exists(&mut env, "NPM_CONFIG_USERCONFIG", &rh.join(".npmrc"), false);
            preserve_if_exists(&mut env, "GOPATH", &rh.join("go"), true);
            preserve_if_exists(&mut env, "BUN_INSTALL", &rh.join(".bun"), true);
            if rh.join(".dotnet").is_dir() && !has_env_ci(&env, "DOTNET_CLI_HOME") {
                set_env_ci(&mut env, "DOTNET_CLI_HOME", &rh.to_string_lossy());
            }
            preserve_if_exists(
                &mut env,
                "NUGET_PACKAGES",
                &rh.join(".nuget").join("packages"),
                true,
            );
            preserve_if_exists(&mut env, "PYENV_ROOT", &rh.join(".pyenv"), true);
            preserve_if_exists(&mut env, "GRADLE_USER_HOME", &rh.join(".gradle"), true);
            preserve_if_exists(&mut env, "DOCKER_CONFIG", &rh.join(".docker"), true);
            preserve_if_exists(
                &mut env,
                "KUBECONFIG",
                &rh.join(".kube").join("config"),
                false,
            );

            if cfg!(target_os = "windows") {
                if let Some(ref la) = real_local_app {
                    preserve_if_exists(&mut env, "PNPM_HOME", &la.join("pnpm"), true);
                    preserve_if_exists(&mut env, "UV_CACHE_DIR", &la.join("uv").join("cache"), true);
                    preserve_if_exists(
                        &mut env,
                        "PIP_CACHE_DIR",
                        &la.join("pip").join("Cache"),
                        true,
                    );
                    preserve_if_exists(&mut env, "POETRY_HOME", &la.join("pypoetry"), true);
                    preserve_if_exists(&mut env, "VOLTA_HOME", &la.join("Volta"), true);
                    preserve_if_exists(&mut env, "FNM_DIR", &la.join("fnm"), true);
                }
            } else {
                preserve_if_exists(
                    &mut env,
                    "PNPM_HOME",
                    &rh.join(".local").join("share").join("pnpm"),
                    true,
                );
                preserve_if_exists(
                    &mut env,
                    "UV_CACHE_DIR",
                    &rh.join(".cache").join("uv"),
                    true,
                );
                preserve_if_exists(
                    &mut env,
                    "PIP_CACHE_DIR",
                    &rh.join(".cache").join("pip"),
                    true,
                );
                preserve_if_exists(
                    &mut env,
                    "POETRY_HOME",
                    &rh.join(".local").join("share").join("pypoetry"),
                    true,
                );
                preserve_if_exists(&mut env, "VOLTA_HOME", &rh.join(".volta"), true);
                preserve_if_exists(
                    &mut env,
                    "FNM_DIR",
                    &rh.join(".local").join("share").join("fnm"),
                    true,
                );
            }
        }

        // Ensure storage_path strictly resides under ~/.aqro/profiles
        let storage = self
            .profiles_base_dir
            .join(profile.agent.as_str())
            .join(sanitize_slug(&profile.alias));
        let _ = fs::create_dir_all(&storage);

        if let Some(ref rh) = real_home {
            let real_ssh = rh.join(".ssh");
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

        // Isolate XDG, Windows AppData, and Claude config dirs strictly inside profile storage
        let xdg_cfg = storage.join(".config");
        let xdg_data = storage.join(".local").join("share");
        let xdg_state = storage.join(".local").join("state");
        let xdg_cache = storage.join(".cache");
        let appdata_roaming = storage.join("AppData").join("Roaming");
        let appdata_local = storage.join("AppData").join("Local");
        for dir in [
            &xdg_cfg,
            &xdg_data,
            &xdg_state,
            &xdg_cache,
            &appdata_roaming,
            &appdata_local,
        ] {
            let _ = fs::create_dir_all(dir);
        }

        set_env_ci(&mut env, "XDG_CONFIG_HOME", &xdg_cfg.to_string_lossy());
        set_env_ci(&mut env, "XDG_DATA_HOME", &xdg_data.to_string_lossy());
        set_env_ci(&mut env, "XDG_STATE_HOME", &xdg_state.to_string_lossy());
        set_env_ci(&mut env, "XDG_CACHE_HOME", &xdg_cache.to_string_lossy());
        set_env_ci(&mut env, "APPDATA", &appdata_roaming.to_string_lossy());
        set_env_ci(&mut env, "LOCALAPPDATA", &appdata_local.to_string_lossy());

        match profile.agent {
            AgentType::Claude => {
                let claude_cfg = storage.join(".claude");
                let _ = fs::create_dir_all(&claude_cfg);
                set_env_ci(&mut env, "CLAUDE_CONFIG_DIR", &claude_cfg.to_string_lossy());
            }
            AgentType::Codex => {
                let codex_cfg = storage.join(".codex");
                let _ = fs::create_dir_all(&codex_cfg);
                set_env_ci(&mut env, "CODEX_HOME", &codex_cfg.to_string_lossy());
            }
            AgentType::Gemini => {
                let gemini_cfg = storage.join(".gemini");
                let _ = fs::create_dir_all(&gemini_cfg);
                set_env_ci(&mut env, "GEMINI_CLI_HOME", &gemini_cfg.to_string_lossy());
            }
            AgentType::Aider => {
                let aider_cfg = storage.join(".aider");
                let _ = fs::create_dir_all(&aider_cfg);
            }
            _ => {}
        }

        let storage_str = storage.to_string_lossy().to_string();
        set_env_ci(&mut env, "USERPROFILE", &storage_str);
        set_env_ci(&mut env, "HOME", &storage_str);
        if let Some((drive, home_path)) = split_windows_drive_and_path(&storage_str) {
            set_env_ci(&mut env, "HOMEDRIVE", drive);
            set_env_ci(&mut env, "HOMEPATH", home_path);
        }
        set_env_ci(&mut env, "AQRO_PROFILE", &profile.alias);
        set_env_ci(&mut env, "AQRO_AGENT", profile.agent.as_str());

        env
    }
}

fn preserve_if_exists(env: &mut HashMap<String, String>, key: &str, path: &Path, expect_dir: bool) {
    if has_env_ci(env, key) {
        return;
    }
    let present = if expect_dir {
        path.is_dir()
    } else {
        path.is_file()
    };
    if present {
        set_env_ci(env, key, &path.to_string_lossy());
    }
}

fn split_windows_drive_and_path(path: &str) -> Option<(&str, &str)> {
    let clean = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = clean.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        Some((&clean[..2], &clean[2..]))
    } else {
        None
    }
}

fn get_env_ci(env: &HashMap<String, String>, key: &str) -> Option<String> {
    env.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.clone())
}

fn has_env_ci(env: &HashMap<String, String>, key: &str) -> bool {
    env.keys().any(|k| k.eq_ignore_ascii_case(key))
}

fn remove_env_ci(env: &mut HashMap<String, String>, key: &str) {
    let existing: Vec<String> = env
        .keys()
        .filter(|k| k.eq_ignore_ascii_case(key))
        .cloned()
        .collect();
    for k in existing {
        env.remove(&k);
    }
}

fn set_env_ci(env: &mut HashMap<String, String>, key: &str, val: &str) {
    remove_env_ci(env, key);
    env.insert(key.to_string(), val.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_prof_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aqro_prof_unit_{prefix}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn with_dir_isolates_keyring_stores_secrets_off_disk_and_scrubs_parent_creds() {
        let dir = temp_prof_dir("secrets");
        let mut pm = ProfileManager::with_dir(dir.clone());
        assert!(!pm.uses_keyring());

        let mut env = HashMap::new();
        env.insert("PUBLIC_FLAG".to_string(), "enabled".to_string());
        let p = pm
            .create(AgentType::Claude, "work", "Work", "", env)
            .expect("create profile");

        let mut secret_updates = HashMap::new();
        secret_updates.insert(
            "ANTHROPIC_API_KEY".to_string(),
            "sk-ant-work-9999".to_string(),
        );
        let updated = pm
            .update(
                &p.id,
                "Work Updated",
                HashMap::from([("PUBLIC_FLAG".to_string(), "v2".to_string())]),
                secret_updates,
                Some("claude-sonnet-4-5".to_string()),
                vec!["--verbose".to_string()],
                true,
            )
            .expect("update profile");

        assert_eq!(updated.name, "Work Updated");
        assert_eq!(updated.secret_keys, vec!["ANTHROPIC_API_KEY"]);
        assert!(updated.isolate_credentials);
        assert_eq!(updated.default_model.as_deref(), Some("claude-sonnet-4-5"));

        // Verify profiles.json on disk NEVER contains the plaintext secret value
        let disk_json = fs::read_to_string(dir.join("profiles.json")).unwrap();
        assert!(!disk_json.contains("sk-ant-work-9999"));
        assert!(disk_json.contains("ANTHROPIC_API_KEY"));

        // Verify parent credential scrubbing + secret hydration
        let mut fake_parent = HashMap::new();
        fake_parent.insert("ANTHROPIC_API_KEY".to_string(), "sk-host-leak".to_string());
        fake_parent.insert("OPENAI_API_KEY".to_string(), "sk-openai-leak".to_string());
        fake_parent.insert("GEMINI_API_KEY".to_string(), "AIzaHostLeak".to_string());
        fake_parent.insert("GOOGLE_API_KEY".to_string(), "AIzaGoogleLeak".to_string());
        fake_parent.insert("OPENROUTER_API_KEY".to_string(), "sk-or-leak".to_string());
        fake_parent.insert("GH_TOKEN".to_string(), "ghp_hostleak".to_string());
        fake_parent.insert("GITHUB_TOKEN".to_string(), "ghp_hostleak2".to_string());

        let scoped = pm.scoped_env_with_base(Some(&p.id), fake_parent.clone());
        assert_eq!(
            scoped.get("ANTHROPIC_API_KEY").map(String::as_str),
            Some("sk-ant-work-9999")
        );
        for leaked in [
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "OPENROUTER_API_KEY",
            "GH_TOKEN",
            "GITHUB_TOKEN",
        ] {
            assert!(
                !scoped.contains_key(leaked),
                "Expected isolated profile to scrub parent credential {leaked}"
            );
        }

        // Verify launch args resolution and shell metacharacter rejection
        assert_eq!(
            pm.resolved_launch_args(Some(&p.id)),
            vec!["--model", "claude-sonnet-4-5", "--verbose"]
        );
        assert!(pm
            .update(
                &p.id,
                "Bad",
                HashMap::new(),
                HashMap::new(),
                None,
                vec!["--foo&calc.exe".to_string()],
                true,
            )
            .is_err());

        // Verify delete purges secret from store
        assert!(pm.delete(&p.id));
        assert!(pm.get_secret(&p.id, "ANTHROPIC_API_KEY").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolates_codex_gemini_and_aider_homes_and_migrates_legacy_json() {
        let dir = temp_prof_dir("ecos");
        let legacy = serde_json::json!([{
            "id": "codex-legacy-1",
            "agent": "codex",
            "alias": "legacy",
            "name": "Legacy",
            "description": "",
            "storagePath": "",
            "env": {
                "OPENAI_API_KEY": "sk-legacy-plaintext",
                "PUBLIC_ENV": "keep-me"
            },
            "defaultModel": null,
            "defaultArgs": [],
            "isDefault": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z"
        }]);
        fs::write(
            dir.join("profiles.json"),
            serde_json::to_string_pretty(&legacy).unwrap(),
        )
        .unwrap();

        let mut pm = ProfileManager::with_dir(dir.clone());
        let migrated = pm.get("codex-legacy-1").unwrap();
        assert!(migrated.secret_keys.contains(&"OPENAI_API_KEY".to_string()));
        assert!(!migrated.env.contains_key("OPENAI_API_KEY"));
        assert_eq!(migrated.env.get("PUBLIC_ENV").map(String::as_str), Some("keep-me"));

        let disk_after = fs::read_to_string(dir.join("profiles.json")).unwrap();
        assert!(!disk_after.contains("sk-legacy-plaintext"));

        let codex_env = pm.scoped_env_with_base(Some(&migrated.id), HashMap::new());
        assert!(codex_env.contains_key("CODEX_HOME"));
        assert_eq!(
            codex_env.get("OPENAI_API_KEY").map(String::as_str),
            Some("sk-legacy-plaintext")
        );

        let gem = pm
            .create(AgentType::Gemini, "gem", "Gemini", "", HashMap::new())
            .unwrap();
        let gem_env = pm.scoped_env_with_base(Some(&gem.id), HashMap::new());
        assert!(gem_env.contains_key("GEMINI_CLI_HOME"));

        let aid = pm
            .create(AgentType::Aider, "aid", "Aider", "", HashMap::new())
            .unwrap();
        let aid_env = pm.scoped_env_with_base(Some(&aid.id), HashMap::new());
        assert!(Path::new(aid_env.get("HOME").unwrap()).join(".aider").is_dir());

        let _ = fs::remove_dir_all(&dir);
    }
}
