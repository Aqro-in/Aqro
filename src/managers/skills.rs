use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::managers::{
    apply_no_window, aqro_home, atomic_write, sanitize_slug, validate_public_https_url,
    validate_socket_addr_public,
};
use crate::types::{
    AgentType, MarketplaceSkill, SavedPrompt, Skill, SkillSource, TemplateType,
};

const MAX_REMOTE_SKILL_BYTES: usize = 512 * 1024;
const MAX_HASHED_SKILL_FILE_BYTES: usize = 2 * 1024 * 1024;

pub const SKILL_ECOSYSTEMS: [(&'static str, AgentType); 7] = [
    (".agents", AgentType::Agy),
    (".claude", AgentType::Claude),
    (".opencode", AgentType::OpenCode),
    (".hermes", AgentType::Hermes),
    (".codex", AgentType::Codex),
    (".gemini", AgentType::Gemini),
    (".aider", AgentType::Aider),
];

pub fn ecosystem_root_for_agent(agent: AgentType) -> &'static str {
    match agent {
        AgentType::Agy | AgentType::Custom => ".agents",
        AgentType::Claude => ".claude",
        AgentType::OpenCode => ".opencode",
        AgentType::Hermes => ".hermes",
        AgentType::Codex => ".codex",
        AgentType::Gemini => ".gemini",
        AgentType::Aider => ".aider",
    }
}

/// Heuristic token estimator (~4 chars per token) for skill context budget badges.
pub fn estimate_tokens(text: &str) -> usize {
    if text.trim().is_empty() {
        return 0;
    }
    text.chars().count().div_ceil(4).max(1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSyncRecord {
    pub slug: String,
    pub vault_hash: Option<String>,
    pub ecosystem_hashes: Vec<(&'static str, Option<String>)>,
    pub in_sync: bool,
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn compute_skill_folder_hash(folder: &Path) -> Option<String> {
    if !folder.is_dir() || is_symlink_path(folder) {
        return None;
    }
    let md_path = folder.join("SKILL.md");
    if !md_path.is_file() || is_symlink_path(&md_path) {
        return None;
    }

    let mut files = Vec::new();
    collect_skill_files_recursive(folder, folder, &mut files);
    files.sort();
    if files.is_empty() {
        return None;
    }

    let mut hasher = Sha256::new();
    for rel in files {
        let full = folder.join(&rel);
        if is_symlink_path(&full) || !full.is_file() {
            continue;
        }
        let Ok(file) = fs::File::open(&full) else {
            return None;
        };
        let mut buf = Vec::new();
        if file
            .take((MAX_HASHED_SKILL_FILE_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .is_err()
        {
            return None;
        }
        if buf.len() > MAX_HASHED_SKILL_FILE_BYTES {
            buf.truncate(MAX_HASHED_SKILL_FILE_BYTES);
        }

        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        if rel.to_ascii_lowercase().ends_with(".md") {
            let normalized: Vec<u8> = buf.into_iter().filter(|&b| b != b'\r').collect();
            hasher.update((normalized.len() as u64).to_le_bytes());
            hasher.update(&normalized);
        } else {
            hasher.update((buf.len() as u64).to_le_bytes());
            hasher.update(&buf);
        }
    }
    Some(hex_encode(&hasher.finalize()))
}

fn is_symlink_path(p: &Path) -> bool {
    fs::symlink_metadata(p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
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

fn is_safe_single_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !is_reserved_windows_name(name)
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
        .replace('{', "&#123;")
        .replace('}', "&#125;")
}

fn escape_code_literal(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\'', "\\'")
}

fn strip_verbatim_prefix(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    #[cfg(target_os = "windows")]
    {
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
    }
    s
}

fn collect_skill_files_recursive(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let ep = entry.path();
        if is_symlink_path(&ep) {
            continue;
        }
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                collect_skill_files_recursive(root, &ep, out);
            } else if ft.is_file() {
                if let Ok(rel) = ep.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
}

fn copy_skill_dir_recursive(
    src_dir: &Path,
    dst_dir: &Path,
    canon_src_root: &Path,
    canon_dst_root: &Path,
) -> Result<(), String> {
    let entries = fs::read_dir(src_dir)
        .map_err(|e| format!("Failed reading skill directory '{}': {e}", src_dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed iterating skill entry: {e}"))?;
        let ep = entry.path();
        if is_symlink_path(&ep) {
            continue;
        }
        let ft = entry
            .file_type()
            .map_err(|e| format!("Failed checking file type for '{}': {e}", ep.display()))?;
        let dst_child = dst_dir.join(entry.file_name());
        if dst_child.exists() && is_symlink_path(&dst_child) {
            return Err(format!(
                "Refusing to overwrite symlinked target '{}'",
                dst_child.display()
            ));
        }

        if ft.is_dir() {
            let canon_sub_src = ep
                .canonicalize()
                .map_err(|e| format!("Failed resolving skill subdir '{}': {e}", ep.display()))?;
            if !canon_sub_src.starts_with(canon_src_root) {
                return Err("Skill subdirectory escaped skill root".to_string());
            }
            fs::create_dir_all(&dst_child).map_err(|e| {
                format!(
                    "Failed creating target subdirectory '{}': {e}",
                    dst_child.display()
                )
            })?;
            let canon_sub_dst = dst_child
                .canonicalize()
                .map_err(|e| format!("Failed verifying target subdir '{}': {e}", dst_child.display()))?;
            if !canon_sub_dst.starts_with(canon_dst_root) {
                return Err("Target skill subdirectory escaped project root".to_string());
            }
            copy_skill_dir_recursive(&ep, &dst_child, canon_src_root, canon_dst_root)?;
        } else if ft.is_file() {
            fs::copy(&ep, &dst_child).map_err(|e| {
                format!(
                    "Failed copying skill file '{}' to '{}': {e}",
                    ep.display(),
                    dst_child.display()
                )
            })?;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct SkillLibrary {
    skills_dir: PathBuf,
    installed_cache: Arc<RwLock<Option<Vec<Skill>>>>,
}

impl SkillLibrary {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_dir(aqro_home().join("skills"))
    }

    pub fn with_dir(skills_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&skills_dir);
        Self {
            skills_dir,
            installed_cache: Arc::new(RwLock::new(None)),
        }
    }

    pub fn invalidate_cache(&self) {
        if let Ok(mut guard) = self.installed_cache.write() {
            *guard = None;
        }
    }

    fn resolve_existing_skill_folder(&self, name: &str) -> Option<(String, PathBuf)> {
        let canon_base = self.skills_dir.canonicalize().ok()?;
        let trimmed = name.trim();
        let candidates = if is_safe_single_component(trimmed) {
            let slug = sanitize_slug(trimmed);
            if slug == trimmed {
                vec![trimmed.to_string()]
            } else {
                vec![trimmed.to_string(), slug]
            }
        } else {
            vec![sanitize_slug(trimmed)]
        };

        for cand in candidates {
            if !is_safe_single_component(&cand) {
                continue;
            }
            let folder = self.skills_dir.join(&cand);
            if !folder.is_dir() || is_symlink_path(&folder) {
                continue;
            }
            if let Ok(canon_target) = folder.canonicalize() {
                if canon_target.starts_with(&canon_base) && canon_target != canon_base {
                    return Some((cand, folder));
                }
            }
        }
        None
    }

    pub fn list_installed(&self) -> Vec<Skill> {
        if let Ok(guard) = self.installed_cache.read() {
            if let Some(ref cached) = *guard {
                return cached.clone();
            }
        }

        let _ = fs::create_dir_all(&self.skills_dir);
        let Ok(entries) = fs::read_dir(&self.skills_dir) else {
            return Vec::new();
        };

        let mut skills = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if is_symlink_path(&path) {
                continue;
            }
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy().to_string();
                if let Some(sk) = self.get_skill(&name) {
                    skills.push(sk);
                }
            }
        }
        skills.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

        if let Ok(mut guard) = self.installed_cache.write() {
            *guard = Some(skills.clone());
        }
        skills
    }

    pub fn get_skill(&self, name: &str) -> Option<Skill> {
        let (resolved_name, folder) = self.resolve_existing_skill_folder(name)?;
        let md_path = folder.join("SKILL.md");
        if is_symlink_path(&md_path) || !md_path.is_file() {
            return None;
        }
        let meta = fs::metadata(&md_path).ok()?;
        if meta.len() > 1024 * 1024 {
            return None;
        }
        let raw = fs::read_to_string(&md_path).ok()?;
        let parsed = parse_skill_markdown(&raw, &resolved_name);
        let mut files = Vec::new();
        collect_skill_files_recursive(&folder, &folder, &mut files);
        files.sort();
        let updated_at = meta
            .modified()
            .ok()
            .map(|st| DateTime::<Utc>::from(st).to_rfc3339())
            .unwrap_or_else(|| Utc::now().to_rfc3339());

        Some(Skill {
            name: resolved_name,
            title: parsed.title,
            description: parsed.description,
            trigger_conditions: parsed.triggers,
            path: folder.to_string_lossy().to_string(),
            content: parsed.body,
            files,
            tags: parsed.tags,
            updated_at,
            source: parsed.source,
        })
    }

    pub fn save_skill(
        &self,
        name: &str,
        title: &str,
        description: &str,
        triggers: &[String],
        tags: &[String],
        content: &str,
    ) -> Result<Skill, String> {
        let safe = sanitize_slug(name);
        let preserved_source = self.get_skill(&safe).and_then(|s| s.source);
        self.save_skill_with_source(
            name,
            title,
            description,
            triggers,
            tags,
            content,
            preserved_source,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_skill_with_source(
        &self,
        name: &str,
        title: &str,
        description: &str,
        triggers: &[String],
        tags: &[String],
        content: &str,
        source: Option<SkillSource>,
    ) -> Result<Skill, String> {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() || !trimmed_name.chars().any(|c| c.is_ascii_alphanumeric()) {
            return Err("Skill slug name must contain alphanumeric characters".to_string());
        }
        let safe = sanitize_slug(trimmed_name);
        if is_reserved_windows_name(&safe) {
            return Err(format!("Skill name '{safe}' is a reserved system device name"));
        }
        let folder = self.skills_dir.join(&safe);
        if folder.exists() && is_symlink_path(&folder) {
            return Err("Refusing to write into symlinked skill directory".to_string());
        }
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

        let md_path = folder.join("SKILL.md");
        if md_path.exists() && is_symlink_path(&md_path) {
            return Err("Refusing to overwrite symlinked SKILL.md".to_string());
        }

        let md = build_skill_markdown(
            &safe,
            if title.trim().is_empty() {
                &safe
            } else {
                title.trim()
            },
            description.trim(),
            triggers,
            tags,
            content,
            source,
        );
        atomic_write(&md_path, md.as_bytes())?;
        self.invalidate_cache();
        self.get_skill(&safe)
            .ok_or_else(|| "Failed to load saved skill".to_string())
    }

    /// Safe bounded skill deletion (prevents symlink & path traversal outside ~/.aqro/skills)
    pub fn delete_skill(&self, name: &str) -> bool {
        let Some((_, folder)) = self.resolve_existing_skill_folder(name) else {
            return false;
        };
        if let (Ok(canon_base), Ok(canon_target)) =
            (self.skills_dir.canonicalize(), folder.canonicalize())
        {
            if canon_target.starts_with(&canon_base) && canon_target != canon_base {
                let ok = fs::remove_dir_all(canon_target).is_ok();
                if ok {
                    self.invalidate_cache();
                }
                return ok;
            }
        }
        false
    }

    pub fn list_marketplace(
        &self,
        search: &str,
        category: &str,
        source_filter: Option<SkillSource>,
    ) -> Vec<MarketplaceSkill> {
        let installed: std::collections::HashSet<String> = self
            .list_installed()
            .into_iter()
            .map(|s| s.name.to_lowercase())
            .collect();

        let q = search.trim().to_lowercase();

        curated_marketplace()
            .into_iter()
            .map(|mut m| {
                m.is_installed = installed.contains(&m.name.to_lowercase());
                m
            })
            .filter(|m| {
                category.is_empty()
                    || category.eq_ignore_ascii_case("All")
                    || m.category.eq_ignore_ascii_case(category)
            })
            .filter(|m| source_filter.map(|sf| m.source == sf).unwrap_or(true))
            .filter(|m| {
                if q.is_empty() {
                    return true;
                }
                m.title.to_lowercase().contains(&q)
                    || m.name.to_lowercase().contains(&q)
                    || m.description.to_lowercase().contains(&q)
                    || m.category.to_lowercase().contains(&q)
                    || m.tags.iter().any(|t| t.to_lowercase().contains(&q))
            })
            .collect()
    }

    pub fn install_marketplace_skill(&self, id_or_name: &str) -> Result<Skill, String> {
        let item = curated_marketplace()
            .into_iter()
            .find(|m| {
                m.id.eq_ignore_ascii_case(id_or_name) || m.name.eq_ignore_ascii_case(id_or_name)
            })
            .ok_or_else(|| format!("Marketplace skill '{id_or_name}' not found"))?;

        self.save_skill_with_source(
            &item.name,
            &item.title,
            &item.description,
            &item.trigger_conditions,
            &item.tags,
            &item.content,
            Some(item.source),
        )
    }

    /// Hardened URL Skill Importer: HTTPS-only, pinning custom DNS resolver against TOCTOU rebinding,
    /// 0 redirects, 15s total deadline, strict UTF-8, and hard 512KB limit (no silent truncation).
    pub fn import_from_url(&self, raw_url: &str) -> Result<Skill, String> {
        let mut candidate = raw_url.trim().to_string();
        if let Some(rest) = candidate.strip_prefix("https://github.com/") {
            let parts: Vec<&str> = rest.splitn(4, '/').collect();
            if parts.len() == 4
                && !parts[0].is_empty()
                && !parts[1].is_empty()
                && parts[2] == "blob"
                && !parts[3].is_empty()
            {
                candidate = format!(
                    "https://raw.githubusercontent.com/{}/{}/{}",
                    parts[0], parts[1], parts[3]
                );
            }
        }

        let validated_url = validate_public_https_url(&candidate)?;

        let agent = ureq::AgentBuilder::new()
            .https_only(true)
            .redirects(0)
            .timeout_connect(Duration::from_secs(6))
            .timeout_read(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .resolver(|netloc: &str| {
                let addrs: Vec<_> = netloc.to_socket_addrs()?.collect();
                if addrs.is_empty() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "Host resolved to zero addresses",
                    ));
                }
                for addr in &addrs {
                    validate_socket_addr_public(addr).map_err(|msg| {
                        std::io::Error::new(std::io::ErrorKind::PermissionDenied, msg)
                    })?;
                }
                Ok(addrs)
            })
            .build();

        let resp = agent
            .get(&validated_url)
            .call()
            .map_err(|e| format!("Failed to fetch skill URL: {e}"))?;

        let status = resp.status();
        if !(200..300).contains(&status) {
            return Err(format!(
                "Remote server returned HTTP {status} (redirects are disabled for SSRF safety; use a direct raw https:// URL)"
            ));
        }

        let mut buf = Vec::new();
        resp.into_reader()
            .take((MAX_REMOTE_SKILL_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed reading response body: {e}"))?;

        if buf.len() > MAX_REMOTE_SKILL_BYTES {
            return Err("Remote skill file exceeds 512 KB limit".to_string());
        }

        let markdown = std::str::from_utf8(&buf)
            .map_err(|_| "Remote file is not valid UTF-8 Markdown text".to_string())?
            .to_string();
        if markdown.contains('\0') {
            return Err("Remote file appears to be binary (contains NUL bytes)".to_string());
        }
        if markdown.trim().is_empty() {
            return Err("Remote Markdown file is empty".to_string());
        }

        let path_part = validated_url.split(['?', '#']).next().unwrap_or(&validated_url);
        let segments: Vec<&str> = path_part.split('/').filter(|s| !s.is_empty()).collect();
        let last_seg = segments.last().copied().unwrap_or("");
        let fallback_name = if last_seg.eq_ignore_ascii_case("SKILL.md") && segments.len() >= 4 {
            segments[segments.len() - 2]
        } else {
            let trimmed = last_seg
                .strip_suffix(".md")
                .or_else(|| last_seg.strip_suffix(".MD"))
                .unwrap_or(last_seg);
            if trimmed.is_empty() || segments.len() <= 2 {
                "imported-skill"
            } else {
                trimmed
            }
        };

        let parsed = parse_skill_markdown(&markdown, fallback_name);
        let tags = if parsed.tags.is_empty() {
            vec!["imported".to_string(), "remote".to_string()]
        } else {
            parsed.tags
        };

        self.save_skill_with_source(
            &parsed.name,
            &parsed.title,
            if parsed.description.is_empty() {
                "Imported remote skill"
            } else {
                &parsed.description
            },
            &parsed.triggers,
            &tags,
            &parsed.body,
            parsed.source.or(Some(SkillSource::Opensource)),
        )
    }

    /// Injects a skill into a target project for a specific agent ecosystem with recursive copy & symlink traversal checks
    pub fn inject_to_project(
        &self,
        project_path: &str,
        skill_name: &str,
        agent: AgentType,
    ) -> Result<(), String> {
        let skill = self
            .get_skill(skill_name)
            .ok_or_else(|| format!("Skill '{skill_name}' not found"))?;
        if !is_safe_single_component(&skill.name) {
            return Err(format!("Unsafe skill folder name '{}'", skill.name));
        }

        let proj = Path::new(project_path);
        if !proj.is_dir() || is_symlink_path(proj) {
            return Err("Target project directory does not exist or is a symlink".to_string());
        }
        let canon_proj = proj
            .canonicalize()
            .map_err(|e| format!("Failed resolving target project path: {e}"))?;

        let ecosystem_root = ecosystem_root_for_agent(agent);

        let eco_dir = proj.join(ecosystem_root);
        let skills_root = eco_dir.join("skills");
        let dst_dir = skills_root.join(&skill.name);
        for ancestor in [&eco_dir, &skills_root, &dst_dir] {
            if ancestor.exists() && is_symlink_path(ancestor) {
                return Err("Refusing to inject skill through symlinked project path".to_string());
            }
        }

        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        let canon_dst = dst_dir
            .canonicalize()
            .map_err(|e| format!("Failed verifying injected skill folder: {e}"))?;
        if !canon_dst.starts_with(&canon_proj) || canon_dst == canon_proj {
            return Err("Injected skill path escaped target project root".to_string());
        }

        let src_dir = Path::new(&skill.path);
        let canon_src = src_dir
            .canonicalize()
            .map_err(|e| format!("Failed resolving source skill folder: {e}"))?;
        copy_skill_dir_recursive(src_dir, &dst_dir, &canon_src, &canon_dst)
    }

    /// Scans all 7 agent ecosystems inside `project_path` and compares hashes against the global vault.
    pub fn scan_project_skills(&self, project_path: &str) -> Vec<SkillSyncRecord> {
        let proj = Path::new(project_path);
        if !proj.is_dir() || is_symlink_path(proj) {
            return Vec::new();
        }
        let Ok(canon_proj) = proj.canonicalize() else {
            return Vec::new();
        };

        let mut slugs: BTreeSet<String> = BTreeSet::new();
        for (eco_root, _) in SKILL_ECOSYSTEMS {
            let eco_dir = proj.join(eco_root);
            let skills_dir = eco_dir.join("skills");
            if is_symlink_path(&eco_dir) || is_symlink_path(&skills_dir) || !skills_dir.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&skills_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if is_symlink_path(&p) || !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if !is_safe_single_component(&name) {
                    continue;
                }
                let md = p.join("SKILL.md");
                if !md.is_file() || is_symlink_path(&md) {
                    continue;
                }
                if let Ok(canon_skill) = p.canonicalize() {
                    if canon_skill.starts_with(&canon_proj) && canon_skill != canon_proj {
                        slugs.insert(name);
                    }
                }
            }
        }

        let mut records: Vec<SkillSyncRecord> = slugs
            .into_iter()
            .map(|slug| {
                let vault_hash = self
                    .resolve_existing_skill_folder(&slug)
                    .and_then(|(_, folder)| compute_skill_folder_hash(&folder));

                let mut ecosystem_hashes = Vec::with_capacity(SKILL_ECOSYSTEMS.len());
                for (eco_root, _) in SKILL_ECOSYSTEMS {
                    let eco_skill_dir = proj.join(eco_root).join("skills").join(&slug);
                    let hash = if eco_skill_dir
                        .canonicalize()
                        .ok()
                        .is_some_and(|c| c.starts_with(&canon_proj) && c != canon_proj)
                    {
                        compute_skill_folder_hash(&eco_skill_dir)
                    } else {
                        None
                    };
                    ecosystem_hashes.push((eco_root, hash));
                }

                let present_hashes: Vec<&String> = ecosystem_hashes
                    .iter()
                    .filter_map(|(_, h)| h.as_ref())
                    .collect();
                let in_sync = match &vault_hash {
                    Some(vh) => !present_hashes.is_empty() && present_hashes.iter().all(|h| *h == vh),
                    None => false,
                };

                SkillSyncRecord {
                    slug,
                    vault_hash,
                    ecosystem_hashes,
                    in_sync,
                }
            })
            .collect();

        records.sort_by(|a, b| a.slug.to_lowercase().cmp(&b.slug.to_lowercase()));
        records
    }

    /// Imports a project-local skill folder (including subdirectories) into `~/.aqro/skills/<slug>`.
    pub fn import_project_skill_to_vault(
        &self,
        project_path: &str,
        slug: &str,
    ) -> Result<Skill, String> {
        let trimmed = slug.trim();
        if !is_safe_single_component(trimmed) {
            return Err(format!("Unsafe skill slug '{slug}'"));
        }
        let proj = Path::new(project_path);
        if !proj.is_dir() || is_symlink_path(proj) {
            return Err("Target project directory does not exist or is a symlink".to_string());
        }
        let canon_proj = proj
            .canonicalize()
            .map_err(|e| format!("Failed resolving target project path: {e}"))?;

        let mut best_src: Option<(std::time::SystemTime, PathBuf)> = None;
        for (eco_root, _) in SKILL_ECOSYSTEMS {
            let cand = proj.join(eco_root).join("skills").join(trimmed);
            let md = cand.join("SKILL.md");
            if is_symlink_path(&cand) || is_symlink_path(&md) || !md.is_file() {
                continue;
            }
            let Ok(canon_cand) = cand.canonicalize() else {
                continue;
            };
            if !canon_cand.starts_with(&canon_proj) || canon_cand == canon_proj {
                continue;
            }
            let mtime = fs::metadata(&md)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            let replace = best_src
                .as_ref()
                .map(|(best_t, _)| mtime > *best_t)
                .unwrap_or(true);
            if replace {
                best_src = Some((mtime, cand));
            }
        }

        let (_, src_dir) = best_src.ok_or_else(|| {
            format!(
                "Skill '{trimmed}' not found in any project ecosystem directory under '{}'",
                proj.display()
            )
        })?;
        let canon_src = src_dir
            .canonicalize()
            .map_err(|e| format!("Failed resolving source project skill: {e}"))?;

        let _ = fs::create_dir_all(&self.skills_dir);
        let canon_vault = self
            .skills_dir
            .canonicalize()
            .map_err(|e| format!("Failed resolving vault skills directory: {e}"))?;
        let dst_dir = self.skills_dir.join(trimmed);
        if dst_dir.exists() && is_symlink_path(&dst_dir) {
            return Err("Refusing to write into symlinked vault skill directory".to_string());
        }
        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        let canon_dst = dst_dir
            .canonicalize()
            .map_err(|e| format!("Failed verifying vault skill directory: {e}"))?;
        if !canon_dst.starts_with(&canon_vault) || canon_dst == canon_vault {
            return Err("Vault skill path escaped vault root".to_string());
        }

        if canon_src != canon_dst {
            copy_skill_dir_recursive(&src_dir, &dst_dir, &canon_src, &canon_dst)?;
        }
        self.invalidate_cache();
        self.get_skill(trimmed)
            .ok_or_else(|| format!("Imported skill '{trimmed}' could not be loaded"))
    }

    /// Synchronizes `slug` across `targets` inside `project_path`, importing from the project if absent from the vault.
    pub fn sync_skill_across_ecosystems(
        &mut self,
        project_path: &str,
        slug: &str,
        targets: &[AgentType],
    ) -> Result<(), String> {
        if targets.is_empty() {
            return Err("No target agent ecosystems selected for sync".to_string());
        }
        if self.get_skill(slug).is_none() {
            self.import_project_skill_to_vault(project_path, slug)?;
        }
        for &ag in targets {
            self.inject_to_project(project_path, slug, ag)?;
        }
        Ok(())
    }

    /// Multi-agent, multi-template Project Scaffolder with strict path & template sanitization
    pub fn scaffold_project(
        &self,
        target_dir: &str,
        project_name: &str,
        template: TemplateType,
        skills: &[String],
        agents: &[AgentType],
        attached_prompts: &[SavedPrompt],
    ) -> Result<String, String> {
        let clean_name = project_name
            .trim_matches(|c: char| c.is_whitespace() || c == '.')
            .to_string();
        if clean_name.is_empty()
            || clean_name.contains("..")
            || clean_name.chars().any(|c| {
                matches!(c, '\\' | '/' | ':' | '<' | '>' | '"' | '|' | '?' | '*') || c.is_control()
            })
            || is_reserved_windows_name(&clean_name)
        {
            return Err(
                "Invalid project folder name (must be a single folder name without path separators or reserved characters)"
                    .to_string(),
            );
        }

        let base = Path::new(target_dir);
        if !base.exists() {
            fs::create_dir_all(base).map_err(|e| format!("Cannot create parent directory: {e}"))?;
        }
        let canon_base = base
            .canonicalize()
            .map_err(|e| format!("Cannot resolve parent directory: {e}"))?;

        let project_path = canon_base.join(&clean_name);
        if project_path.exists() && is_symlink_path(&project_path) {
            return Err("Target project path is a symlink".to_string());
        }
        fs::create_dir_all(&project_path)
            .map_err(|e| format!("Failed creating project folder: {e}"))?;

        let canon_proj = project_path
            .canonicalize()
            .map_err(|e| format!("Failed verifying project folder: {e}"))?;
        if !canon_proj.starts_with(&canon_base) || canon_proj == canon_base {
            return Err("Project path escaped parent directory".to_string());
        }

        let gitignore = "node_modules/\ntarget/\ndist/\nbuild/\n.env\n.env.local\n*.log\n__pycache__/\n.venv/\nvenv/\n";
        atomic_write(&canon_proj.join(".gitignore"), gitignore.as_bytes())?;

        let pkg_slug = sanitize_slug(&clean_name);
        let html_safe = escape_html(&clean_name);
        let lit_safe = escape_code_literal(&clean_name);
        let rust_fmt_safe = lit_safe.replace('{', "{{").replace('}', "}}");
        let cargo_pkg = if pkg_slug.starts_with(|c: char| c.is_ascii_digit()) {
            format!("app-{pkg_slug}")
        } else {
            pkg_slug.clone()
        };

        match template {
            TemplateType::Empty => {}
            TemplateType::ReactVite => {
                let pkg = serde_json::json!({
                    "name": pkg_slug,
                    "version": "0.1.0",
                    "type": "module",
                    "scripts": {
                        "dev": "vite",
                        "build": "tsc && vite build",
                        "preview": "vite preview"
                    },
                    "dependencies": {
                        "react": "^19.0.0",
                        "react-dom": "^19.0.0"
                    },
                    "devDependencies": {
                        "@types/react": "^19.0.0",
                        "@types/react-dom": "^19.0.0",
                        "@vitejs/plugin-react": "^4.3.0",
                        "typescript": "^5.7.0",
                        "vite": "^6.0.0"
                    }
                });
                let pkg_json = serde_json::to_string_pretty(&pkg)
                    .map_err(|e| format!("Failed serializing package.json: {e}"))?;
                atomic_write(&canon_proj.join("package.json"), pkg_json.as_bytes())?;

                let tsconfig = serde_json::json!({
                    "compilerOptions": {
                        "target": "ES2022",
                        "useDefineForClassFields": true,
                        "lib": ["ES2022", "DOM", "DOM.Iterable"],
                        "module": "ESNext",
                        "skipLibCheck": true,
                        "moduleResolution": "bundler",
                        "allowImportingTsExtensions": true,
                        "resolveJsonModule": true,
                        "isolatedModules": true,
                        "noEmit": true,
                        "jsx": "react-jsx",
                        "strict": true
                    },
                    "include": ["src"]
                });
                let tsconfig_json = serde_json::to_string_pretty(&tsconfig)
                    .map_err(|e| format!("Failed serializing tsconfig.json: {e}"))?;
                atomic_write(&canon_proj.join("tsconfig.json"), tsconfig_json.as_bytes())?;

                atomic_write(
                    &canon_proj.join("vite.config.ts"),
                    b"import { defineConfig } from 'vite';\nimport react from '@vitejs/plugin-react';\n\nexport default defineConfig({\n  plugins: [react()],\n});\n",
                )?;

                let src = canon_proj.join("src");
                fs::create_dir_all(&src)
                    .map_err(|e| format!("Failed creating src directory: {e}"))?;
                atomic_write(
                    &src.join("App.tsx"),
                    format!("export default function App() {{\n  return (\n    <main style={{ padding: '2rem', fontFamily: 'system-ui, sans-serif' }}>\n      <h1>{html_safe}</h1>\n      <p>Scaffolded with Aqro Pure Rust Orchestrator.</p>\n    </main>\n  );\n}}\n").as_bytes(),
                )?;
                atomic_write(
                    &src.join("main.tsx"),
                    b"import React from 'react';\nimport ReactDOM from 'react-dom/client';\nimport App from './App';\n\nReactDOM.createRoot(document.getElementById('root')!).render(<App />);\n",
                )?;
                atomic_write(
                    &canon_proj.join("index.html"),
                    format!("<!DOCTYPE html>\n<html lang=\"en\">\n<head><meta charset=\"UTF-8\" /><title>{html_safe}</title></head>\n<body><div id=\"root\"></div><script type=\"module\" src=\"/src/main.tsx\"></script></body>\n</html>\n").as_bytes(),
                )?;
            }
            TemplateType::NodeTs => {
                let pkg = serde_json::json!({
                    "name": pkg_slug,
                    "version": "0.1.0",
                    "type": "module",
                    "scripts": {
                        "start": "tsx src/index.ts",
                        "build": "tsc"
                    },
                    "devDependencies": {
                        "@types/node": "^22.0.0",
                        "tsx": "^4.19.0",
                        "typescript": "^5.7.0"
                    }
                });
                let pkg_json = serde_json::to_string_pretty(&pkg)
                    .map_err(|e| format!("Failed serializing package.json: {e}"))?;
                atomic_write(&canon_proj.join("package.json"), pkg_json.as_bytes())?;

                let tsconfig = serde_json::json!({
                    "compilerOptions": {
                        "target": "ES2022",
                        "module": "NodeNext",
                        "moduleResolution": "NodeNext",
                        "outDir": "dist",
                        "rootDir": "src",
                        "strict": true,
                        "esModuleInterop": true,
                        "skipLibCheck": true,
                        "forceConsistentCasingInFileNames": true
                    },
                    "include": ["src"]
                });
                let tsconfig_json = serde_json::to_string_pretty(&tsconfig)
                    .map_err(|e| format!("Failed serializing tsconfig.json: {e}"))?;
                atomic_write(&canon_proj.join("tsconfig.json"), tsconfig_json.as_bytes())?;

                let src = canon_proj.join("src");
                fs::create_dir_all(&src)
                    .map_err(|e| format!("Failed creating src directory: {e}"))?;
                atomic_write(
                    &src.join("index.ts"),
                    format!("console.log('Starting {lit_safe}...');\n").as_bytes(),
                )?;
            }
            TemplateType::PythonFastApi => {
                atomic_write(
                    &canon_proj.join("requirements.txt"),
                    b"fastapi>=0.115.0\nuvicorn>=0.32.0\npydantic>=2.10.0\n",
                )?;
                atomic_write(
                    &canon_proj.join("main.py"),
                    format!("from fastapi import FastAPI\n\napp = FastAPI(title=\"{lit_safe}\")\n\n@app.get(\"/\")\ndef root():\n    return {{\"project\": \"{lit_safe}\", \"status\": \"ok\"}}\n").as_bytes(),
                )?;
            }
            TemplateType::RustCargo => {
                let cargo_toml = format!(
                    "[package]\nname = \"{cargo_pkg}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n"
                );
                atomic_write(&canon_proj.join("Cargo.toml"), cargo_toml.as_bytes())?;
                let src = canon_proj.join("src");
                fs::create_dir_all(&src)
                    .map_err(|e| format!("Failed creating src directory: {e}"))?;
                atomic_write(
                    &src.join("main.rs"),
                    format!("fn main() {{\n    println!(\"Hello from {rust_fmt_safe}!\");\n}}\n").as_bytes(),
                )?;
            }
        }

        let mut git_cmd = Command::new("git");
        git_cmd.current_dir(&canon_proj).arg("init");
        apply_no_window(&mut git_cmd);
        let _ = git_cmd.output();

        let target_agents: Vec<AgentType> = if agents.is_empty() {
            vec![AgentType::Agy]
        } else {
            agents.to_vec()
        };
        let canon_proj_str = canon_proj.to_string_lossy().to_string();
        for sk in skills {
            for &ag in &target_agents {
                self.inject_to_project(&canon_proj_str, sk, ag)?;
            }
        }

        if !attached_prompts.is_empty() {
            let mut prompt_doc = format!("# {clean_name} — Attached Context & Prompts\n\n");
            for p in attached_prompts {
                prompt_doc.push_str(&format!("## {} ({})\n\n", p.title, p.category));
                if !p.tags.is_empty() {
                    prompt_doc.push_str(&format!("Tags: {}\n\n", p.tags.join(", ")));
                }
                prompt_doc.push_str(p.content.trim_end());
                prompt_doc.push_str("\n\n---\n\n");
            }
            atomic_write(
                &canon_proj.join("CONTEXT_PROMPTS.md"),
                prompt_doc.as_bytes(),
            )?;
        }

        let readme = canon_proj.join("README.md");
        if !readme.exists() {
            let skills_md = if skills.is_empty() {
                "- None".to_string()
            } else {
                skills
                    .iter()
                    .map(|s| format!("- `{s}`"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let prompts_section = if attached_prompts.is_empty() {
                String::new()
            } else {
                "\n- Attached Prompts: [CONTEXT_PROMPTS.md](./CONTEXT_PROMPTS.md)".to_string()
            };
            atomic_write(
                &readme,
                format!(
                    "# {clean_name}\n\nScaffolded and orchestrated with **Aqro**.\n\n- Template: `{}`{prompts_section}\n\n## Installed Agent Skills\n{skills_md}\n",
                    template.title()
                )
                .as_bytes(),
            )?;
        }

        Ok(strip_verbatim_prefix(&canon_proj))
    }
}

struct ParsedSkill {
    name: String,
    title: String,
    description: String,
    triggers: Vec<String>,
    tags: Vec<String>,
    source: Option<SkillSource>,
    body: String,
}

enum YamlBlockState {
    None,
    List(String),
    BlockScalar {
        key: String,
        folded: bool,
        strip_trailing: bool,
        indent: Option<usize>,
        lines: Vec<String>,
    },
}

fn split_frontmatter(raw: &str) -> Option<(&str, &str)> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let after_open = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))?;
    let mut offset = 0usize;
    for segment in after_open.split_inclusive('\n') {
        let line = segment.trim_end_matches('\n').trim_end_matches('\r');
        if line.trim_end() == "---" {
            let fm = &after_open[..offset];
            let body = &after_open[offset + segment.len()..];
            return Some((fm, body));
        }
        offset += segment.len();
    }
    let tail = after_open[offset..].trim_end_matches('\r');
    if tail.trim_end() == "---" {
        let fm = &after_open[..offset];
        return Some((fm, ""));
    }
    None
}

fn unescape_yaml_double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        unescape_yaml_double_quoted(&t[1..t.len() - 1])
    } else if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        t[1..t.len() - 1].replace("''", "'")
    } else {
        t.to_string()
    }
}

fn parse_skill_source(val: &str) -> Option<SkillSource> {
    match val.trim().to_ascii_lowercase().as_str() {
        "agy" | "antigravity" | "google antigravity" => Some(SkillSource::Agy),
        "claude" | "anthropic" | "anthropic / claude" => Some(SkillSource::Claude),
        "opensource" | "open-source" | "open source" => Some(SkillSource::Opensource),
        _ => None,
    }
}

fn format_skill_source(src: SkillSource) -> &'static str {
    match src {
        SkillSource::Agy => "agy",
        SkillSource::Claude => "claude",
        SkillSource::Opensource => "opensource",
    }
}

fn finalize_block_scalar(lines: &[String], folded: bool, strip_trailing: bool) -> String {
    let mut trimmed_lines = lines.to_vec();
    while trimmed_lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        trimmed_lines.pop();
    }
    let mut out = if folded {
        let mut buf = String::new();
        for (idx, line) in trimmed_lines.iter().enumerate() {
            if idx > 0 {
                if line.is_empty() || trimmed_lines[idx - 1].is_empty() {
                    buf.push('\n');
                } else {
                    buf.push(' ');
                }
            }
            buf.push_str(line);
        }
        buf
    } else {
        trimmed_lines.join("\n")
    };
    if strip_trailing {
        out = out.trim_end_matches('\n').to_string();
    }
    out
}

fn parse_skill_markdown(raw: &str, fallback_name: &str) -> ParsedSkill {
    let mut name = sanitize_slug(fallback_name);
    let mut explicit_title: Option<String> = None;
    let mut description = String::new();
    let mut triggers = Vec::new();
    let mut tags = Vec::new();
    let mut source: Option<SkillSource> = None;
    let mut body = raw.strip_prefix('\u{feff}').unwrap_or(raw).to_string();

    if let Some((fm, rest_body)) = split_frontmatter(raw) {
        body = rest_body.trim_start().to_string();
        let mut state = YamlBlockState::None;

        let apply_block = |key: &str,
                           val: String,
                           explicit_title: &mut Option<String>,
                           description: &mut String| {
            match key {
                "title" if !val.trim().is_empty() => *explicit_title = Some(val),
                "description" => *description = val,
                _ => {}
            }
        };

        for raw_line in fm.lines() {
            let line = raw_line.trim_end_matches('\r');

            if let YamlBlockState::BlockScalar {
                ref key,
                folded,
                strip_trailing,
                ref mut indent,
                ref mut lines,
            } = state
            {
                let leading_ws = line.len() - line.trim_start_matches([' ', '\t']).len();
                if line.trim().is_empty() {
                    lines.push(String::new());
                    continue;
                }
                if leading_ws > 0 {
                    let base_indent = *indent.get_or_insert(leading_ws);
                    let cut = base_indent.min(leading_ws);
                    lines.push(line[cut..].to_string());
                    continue;
                }
                let val = finalize_block_scalar(lines, folded, strip_trailing);
                apply_block(key, val, &mut explicit_title, &mut description);
                state = YamlBlockState::None;
            }

            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            if let YamlBlockState::List(ref list_key) = state {
                if let Some(item_raw) = trimmed.strip_prefix("- ").or_else(|| {
                    if trimmed == "-" {
                        Some("")
                    } else {
                        None
                    }
                }) {
                    let item = unquote_yaml_scalar(item_raw);
                    if !item.is_empty() {
                        match list_key.as_str() {
                            "triggers" => triggers.push(item),
                            "tags" => tags.push(item),
                            _ => {}
                        }
                    }
                    continue;
                }
                state = YamlBlockState::None;
            }

            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_lowercase();
                let v_trim = v.trim();
                match key.as_str() {
                    "name" => {
                        let u = unquote_yaml_scalar(v_trim);
                        if !u.is_empty() {
                            name = sanitize_slug(&u);
                        }
                    }
                    "title" => {
                        if matches!(v_trim, "|" | "|-" | ">" | ">-") {
                            state = YamlBlockState::BlockScalar {
                                key,
                                folded: v_trim.starts_with('>'),
                                strip_trailing: v_trim.ends_with('-'),
                                indent: None,
                                lines: Vec::new(),
                            };
                        } else {
                            let u = unquote_yaml_scalar(v_trim);
                            if !u.is_empty() {
                                explicit_title = Some(u);
                            }
                        }
                    }
                    "description" => {
                        if matches!(v_trim, "|" | "|-" | ">" | ">-") {
                            state = YamlBlockState::BlockScalar {
                                key,
                                folded: v_trim.starts_with('>'),
                                strip_trailing: v_trim.ends_with('-'),
                                indent: None,
                                lines: Vec::new(),
                            };
                        } else {
                            description = unquote_yaml_scalar(v_trim);
                        }
                    }
                    "triggers" | "triggerconditions" | "trigger_conditions" | "trigger-conditions" => {
                        if v_trim.is_empty() {
                            state = YamlBlockState::List("triggers".to_string());
                        } else {
                            triggers = parse_list_field(v_trim);
                        }
                    }
                    "tags" => {
                        if v_trim.is_empty() {
                            state = YamlBlockState::List("tags".to_string());
                        } else {
                            tags = parse_list_field(v_trim);
                        }
                    }
                    "source" => {
                        source = parse_skill_source(&unquote_yaml_scalar(v_trim));
                    }
                    _ => {
                        if v_trim.is_empty() {
                            state = YamlBlockState::List(String::new());
                        }
                    }
                }
            }
        }

        if let YamlBlockState::BlockScalar {
            key,
            folded,
            strip_trailing,
            lines,
            ..
        } = state
        {
            let val = finalize_block_scalar(&lines, folded, strip_trailing);
            apply_block(&key, val, &mut explicit_title, &mut description);
        }
    }

    let title = explicit_title.unwrap_or_else(|| {
        body.lines()
            .find_map(|l| l.strip_prefix("# "))
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| {
                if fallback_name.eq_ignore_ascii_case("SKILL") || fallback_name == "imported-skill"
                {
                    name.clone()
                } else {
                    fallback_name.to_string()
                }
            })
    });

    ParsedSkill {
        name,
        title,
        description,
        triggers,
        tags,
        source,
        body,
    }
}

fn parse_list_field(val: &str) -> Vec<String> {
    let inner = val.trim();
    let body = if inner.starts_with('[') && inner.ends_with(']') && inner.len() >= 2 {
        &inner[1..inner.len() - 1]
    } else {
        inner
    };
    if body.trim().is_empty() {
        return Vec::new();
    }

    let mut items = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = body.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some('"') => {
                if c == '\\' {
                    match chars.next() {
                        Some('\\') => cur.push('\\'),
                        Some('"') => cur.push('"'),
                        Some('n') => cur.push('\n'),
                        Some('r') => cur.push('\r'),
                        Some('t') => cur.push('\t'),
                        Some(other) => {
                            cur.push('\\');
                            cur.push(other);
                        }
                        None => cur.push('\\'),
                    }
                } else if c == '"' {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            Some('\'') => {
                if c == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                        cur.push('\'');
                    } else {
                        quote = None;
                    }
                } else {
                    cur.push(c);
                }
            }
            _ => match c {
                '"' | '\'' if cur.trim().is_empty() => {
                    cur.clear();
                    quote = Some(c);
                }
                ',' => {
                    let trimmed = cur.trim().to_string();
                    if !trimmed.is_empty() {
                        items.push(trimmed);
                    }
                    cur.clear();
                }
                _ => cur.push(c),
            },
        }
    }

    let trimmed = cur.trim().to_string();
    if !trimmed.is_empty() {
        items.push(trimmed);
    }
    items
}

fn sanitize_yaml_scalar(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n')
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn build_skill_markdown(
    name: &str,
    title: &str,
    description: &str,
    triggers: &[String],
    tags: &[String],
    content: &str,
    source: Option<SkillSource>,
) -> String {
    let safe_title = sanitize_yaml_scalar(title);
    let safe_desc = sanitize_yaml_scalar(description);
    let trig_str = triggers
        .iter()
        .map(|t| format!("\"{}\"", sanitize_yaml_scalar(t)))
        .collect::<Vec<_>>()
        .join(", ");
    let tag_str = tags
        .iter()
        .map(|t| format!("\"{}\"", sanitize_yaml_scalar(t)))
        .collect::<Vec<_>>()
        .join(", ");
    let source_line = source
        .map(|s| format!("source: {}\n", format_skill_source(s)))
        .unwrap_or_default();
    format!(
        "---\nname: {name}\ntitle: \"{safe_title}\"\ndescription: \"{safe_desc}\"\ntriggers: [{trig_str}]\ntags: [{tag_str}]\n{source_line}---\n\n{}\n",
        content.trim()
    )
}

fn curated_marketplace() -> Vec<MarketplaceSkill> {
    vec![
        MarketplaceSkill {
            id: "agy-subagent-orchestrator".into(),
            name: "agy-subagent-orchestrator".into(),
            title: "Multi-Agent Subagent Coordinator".into(),
            description: "Decomposes complex engineering goals into bounded parallel tasks with clean contracts and verification gates.".into(),
            category: "Architecture".into(),
            source: SkillSource::Agy,
            author: "Google Antigravity".into(),
            version: "2.0.0".into(),
            downloads: 19400,
            stars: 1420,
            trigger_conditions: vec!["orchestrate".into(), "multi-agent".into(), "complex refactor".into()],
            tags: vec!["agy".into(), "orchestration".into(), "architecture".into()],
            content: "# Multi-Agent Coordinator Skill\n\n1. Break multifaceted tasks into independent bounded modules.\n2. Define strict interface contracts prior to parallel edits.\n3. Synthesize outputs and run full build/test verification.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "rust-systems-architect".into(),
            name: "rust-systems-architect".into(),
            title: "Idiomatic Rust & Zero-Copy Systems Pro".into(),
            description: "Writes safe, high-throughput Rust with zero-cost abstractions, ergonomic error types, lock-free concurrency, and zero warnings.".into(),
            category: "Languages".into(),
            source: SkillSource::Opensource,
            author: "Rust Community".into(),
            version: "2.3.0".into(),
            downloads: 28900,
            stars: 2450,
            trigger_conditions: vec!["rust".into(), "cargo".into(), "concurrency".into(), "performance".into()],
            tags: vec!["rust".into(), "systems".into(), "performance".into()],
            content: "# Idiomatic Rust Systems Skill\n\n- Prefer ownership clarity and borrowed slices over unnecessary clones.\n- Keep lock scopes minimal and never hold Mutexes across blocking I/O.\n- Enforce `cargo clippy` cleanliness and zero `unwrap()` on fallible external inputs.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "system-architecture-designer".into(),
            name: "system-architecture-designer".into(),
            title: "System & Distributed Microservices Architect".into(),
            description: "Designs scalable distributed systems, Domain-Driven boundaries (DDD), event-driven pipelines, and resilient fault-tolerant services.".into(),
            category: "Architecture".into(),
            source: SkillSource::Claude,
            author: "Anthropic / Claude Code".into(),
            version: "2.1.0".into(),
            downloads: 18400,
            stars: 1240,
            trigger_conditions: vec!["system design".into(), "ddd".into(), "microservices".into()],
            tags: vec!["architecture".into(), "ddd".into(), "scalability".into()],
            content: "# System Architecture Skill\n\n1. Isolate Core Domain from infrastructure adapters.\n2. Define explicit schema contracts and idempotency keys.\n3. Build timeouts, retries with jitter, and graceful degradation.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "api-schema-designer".into(),
            name: "api-schema-designer".into(),
            title: "REST, GraphQL & gRPC Protocol Architect".into(),
            description: "Architects OpenAPI 3.1 specs, GraphQL schemas with DataLoader batching, and gRPC Protobuf contracts.".into(),
            category: "Backend".into(),
            source: SkillSource::Claude,
            author: "Anthropic / Claude Code".into(),
            version: "1.8.2".into(),
            downloads: 12900,
            stars: 940,
            trigger_conditions: vec!["design api".into(), "openapi".into(), "graphql".into(), "grpc".into()],
            tags: vec!["api".into(), "backend".into(), "openapi".into()],
            content: "# API Schema Designer Skill\n\n- Enforce consistent resource naming, cursor pagination, and RFC 9457 Problem Details error payloads.\n- Version breaking changes explicitly and validate inputs at system edges.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "tdd-assistant".into(),
            name: "tdd-assistant".into(),
            title: "Red-Green-Refactor TDD Specialist".into(),
            description: "Enforces strict red-green-refactor cycles, deterministic unit/integration suites, and clean boundary fakes.".into(),
            category: "Testing".into(),
            source: SkillSource::Claude,
            author: "Anthropic / Claude Code".into(),
            version: "1.9.0".into(),
            downloads: 21500,
            stars: 1510,
            trigger_conditions: vec!["write tests".into(), "tdd".into(), "unit test".into()],
            tags: vec!["testing".into(), "tdd".into(), "qa".into()],
            content: "# TDD Specialist Skill\n\n1. Write a failing test proving the bug or missing behavior.\n2. Write minimal code to turn the test green.\n3. Refactor duplication while keeping the entire suite deterministic.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "owasp-security-auditor".into(),
            name: "owasp-security-auditor".into(),
            title: "OWASP AppSec & Threat Modeling Auditor".into(),
            description: "Audits codebases for command injection, SSRF, SQLi, path traversal, auth bypasses, and secret exposure.".into(),
            category: "Security".into(),
            source: SkillSource::Agy,
            author: "Google Antigravity".into(),
            version: "2.2.0".into(),
            downloads: 24700,
            stars: 1890,
            trigger_conditions: vec!["security audit".into(), "owasp".into(), "vulnerability".into()],
            tags: vec!["security".into(), "appsec".into(), "owasp".into()],
            content: "# OWASP Security Auditor Skill\n\n- Never pass untrusted strings into shells; use parameterized queries and argument arrays.\n- Canonicalize paths and verify root prefixes before file mutations.\n- Enforce strict Origin and token validation on local/remote endpoints.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "nextjs-app-router-expert".into(),
            name: "nextjs-app-router-expert".into(),
            title: "Next.js App Router & React 19 Pro".into(),
            description: "Enforces Server Components, Server Actions, Suspense streaming boundaries, and Core Web Vitals best practices.".into(),
            category: "Frontend".into(),
            source: SkillSource::Opensource,
            author: "Open Source Community".into(),
            version: "3.0.1".into(),
            downloads: 23100,
            stars: 1650,
            trigger_conditions: vec!["nextjs".into(), "react 19".into(), "rsc".into()],
            tags: vec!["nextjs".into(), "react".into(), "frontend".into()],
            content: "# Next.js & React 19 Skill\n\n- Keep components server-first; isolate `'use client'` to interactive leaves.\n- Use Suspense boundaries and explicit cache invalidation.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "postgres-query-optimizer".into(),
            name: "postgres-query-optimizer".into(),
            title: "PostgreSQL Indexing & Query Planner Pro".into(),
            description: "Optimizes EXPLAIN ANALYZE plans, composite/partial indexes, zero-downtime migrations, and connection pooling.".into(),
            category: "Backend".into(),
            source: SkillSource::Opensource,
            author: "Open Source Community".into(),
            version: "1.7.0".into(),
            downloads: 16800,
            stars: 1180,
            trigger_conditions: vec!["postgres".into(), "sql slow".into(), "migration".into()],
            tags: vec!["postgres".into(), "database".into(), "sql".into()],
            content: "# PostgreSQL Optimizer Skill\n\n- Inspect `EXPLAIN (ANALYZE, BUFFERS)` before adding indexes.\n- Use `CREATE INDEX CONCURRENTLY` and expand-contract migrations for zero downtime.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "git-workflow".into(),
            name: "git-workflow".into(),
            title: "Conventional Commits & Clean Git Workflow".into(),
            description: "Guides atomic conventional commits, clean history, safe rebasing, and never force-pushing without approval.".into(),
            category: "DevOps".into(),
            source: SkillSource::Agy,
            author: "Google Antigravity".into(),
            version: "1.5.0".into(),
            downloads: 19200,
            stars: 1320,
            trigger_conditions: vec!["git commit".into(), "branching".into(), "pr".into()],
            tags: vec!["git".into(), "devops".into(), "workflow".into()],
            content: "# Git Workflow Skill\n\n- Format commits as `feat|fix|refactor|perf|test|chore(scope): summary`.\n- Keep commits atomic and never push to remotes without explicit user confirmation.".into(),
            is_installed: false,
        },
        MarketplaceSkill {
            id: "docker-kubernetes-hardening".into(),
            name: "docker-kubernetes-hardening".into(),
            title: "Multi-Stage Docker & K8s Production Hardening".into(),
            description: "Creates minimal distroless/alpine images, non-root containers, readiness probes, and resource budgets.".into(),
            category: "DevOps".into(),
            source: SkillSource::Opensource,
            author: "Cloud Native Community".into(),
            version: "1.6.4".into(),
            downloads: 14500,
            stars: 990,
            trigger_conditions: vec!["dockerfile".into(), "kubernetes".into(), "container".into()],
            tags: vec!["docker".into(), "k8s".into(), "devops".into()],
            content: "# Container Hardening Skill\n\n- Use multi-stage builds, pinned digests, non-root UID, and read-only root filesystems where possible.".into(),
            is_installed: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_skills_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aqro_skills_unit_{prefix}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn injects_and_scaffolds_for_codex_gemini_and_aider_ecosystems() {
        let tmp = temp_skills_dir("ecosystems");
        let mut lib = SkillLibrary::with_dir(tmp.join("vault"));
        lib.save_skill(
            "tdd-guard",
            "TDD Guard",
            "Enforces red-green-refactor",
            &["tdd".into()],
            &["testing".into()],
            "# TDD\nWrite failing test first.",
        )
        .unwrap();

        let proj_root = tmp.join("projects");
        let proj = lib
            .scaffold_project(
                &proj_root.to_string_lossy(),
                "demo-multi",
                TemplateType::Empty,
                &["tdd-guard".to_string()],
                &[AgentType::Codex, AgentType::Gemini, AgentType::Aider],
                &[],
            )
            .unwrap();

        let proj_p = Path::new(&proj);
        assert!(proj_p.join(".codex/skills/tdd-guard/SKILL.md").is_file());
        assert!(proj_p.join(".gemini/skills/tdd-guard/SKILL.md").is_file());
        assert!(proj_p.join(".aider/skills/tdd-guard/SKILL.md").is_file());

        let records = lib.scan_project_skills(&proj);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].slug, "tdd-guard");
        assert!(records[0].in_sync);
        assert!(records[0].vault_hash.is_some());

        // Induce drift in .gemini/skills/tdd-guard
        fs::write(
            proj_p.join(".gemini/skills/tdd-guard/SKILL.md"),
            "---\nname: tdd-guard\n---\n# Modified locally\n",
        )
        .unwrap();
        let drifted = lib.scan_project_skills(&proj);
        assert!(!drifted[0].in_sync);

        // Re-sync from vault restores sync
        lib.sync_skill_across_ecosystems(&proj, "tdd-guard", &[AgentType::Gemini])
            .unwrap();
        let resynced = lib.scan_project_skills(&proj);
        assert!(resynced[0].in_sync);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scans_local_only_skill_and_syncs_via_vault() {
        let tmp = temp_skills_dir("local_sync");
        let mut lib = SkillLibrary::with_dir(tmp.join("vault"));
        let proj = tmp.join("proj");
        let local_skill_dir = proj.join(".claude").join("skills").join("local-reviewer");
        fs::create_dir_all(local_skill_dir.join("scripts")).unwrap();
        fs::write(
            local_skill_dir.join("SKILL.md"),
            "---\nname: local-reviewer\n---\n# Local Reviewer\n",
        )
        .unwrap();
        fs::write(local_skill_dir.join("scripts").join("lint.sh"), "echo ok\n").unwrap();

        let initial = lib.scan_project_skills(&proj.to_string_lossy());
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].slug, "local-reviewer");
        assert!(initial[0].vault_hash.is_none());
        assert!(!initial[0].in_sync);

        lib.sync_skill_across_ecosystems(
            &proj.to_string_lossy(),
            "local-reviewer",
            &[AgentType::Agy, AgentType::Claude, AgentType::Codex],
        )
        .unwrap();

        assert!(lib.get_skill("local-reviewer").is_some());
        assert!(proj.join(".agents/skills/local-reviewer/scripts/lint.sh").is_file());
        assert!(proj.join(".codex/skills/local-reviewer/scripts/lint.sh").is_file());

        let synced = lib.scan_project_skills(&proj.to_string_lossy());
        assert_eq!(synced.len(), 1);
        assert!(synced[0].in_sync);

        assert_eq!(estimate_tokens(""), 0);
        assert!(estimate_tokens("hello world") >= 3);

        let _ = fs::remove_dir_all(&tmp);
    }
}
