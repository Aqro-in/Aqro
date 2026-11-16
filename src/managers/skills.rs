use chrono::Utc;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::managers::{
    apply_no_window, aqro_home, atomic_write, sanitize_slug, validate_public_https_url,
};
use crate::types::{
    AgentType, MarketplaceSkill, SavedPrompt, Skill, SkillSource, TemplateType,
};

fn is_symlink_path(p: &Path) -> bool {
    fs::symlink_metadata(p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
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

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn escape_code_literal(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\'', "\\'")
}

#[derive(Clone)]
pub struct SkillLibrary {
    skills_dir: PathBuf,
    installed_cache: Arc<RwLock<Option<Vec<Skill>>>>,
}

impl SkillLibrary {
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
        skills.sort_by(|a, b| a.name.cmp(&b.name));

        if let Ok(mut guard) = self.installed_cache.write() {
            *guard = Some(skills.clone());
        }
        skills
    }

    pub fn get_skill(&self, name: &str) -> Option<Skill> {
        let safe = sanitize_slug(name);
        let folder = self.skills_dir.join(&safe);
        if is_symlink_path(&folder) {
            return None;
        }
        let md_path = folder.join("SKILL.md");
        if is_symlink_path(&md_path) || !md_path.is_file() {
            return None;
        }
        let meta = fs::metadata(&md_path).ok()?;
        if meta.len() > 1024 * 1024 {
            return None;
        }
        let raw = fs::read_to_string(&md_path).ok()?;
        let parsed = parse_skill_markdown(&raw, &safe);
        let files = fs::read_dir(&folder)
            .ok()
            .map(|rd| {
                rd.flatten()
                    .filter(|f| !is_symlink_path(&f.path()))
                    .map(|f| f.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();

        Some(Skill {
            name: safe,
            title: parsed.title,
            description: parsed.description,
            trigger_conditions: parsed.triggers,
            path: folder.to_string_lossy().to_string(),
            content: parsed.body,
            files,
            tags: parsed.tags,
            updated_at: Utc::now().to_rfc3339(),
            source: None,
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
        );
        atomic_write(&md_path, md.as_bytes())?;
        self.invalidate_cache();
        self.get_skill(&safe)
            .ok_or_else(|| "Failed to load saved skill".to_string())
    }

    /// Safe bounded skill deletion (prevents symlink & path traversal outside ~/.aqro/skills)
    pub fn delete_skill(&self, name: &str) -> bool {
        let safe = sanitize_slug(name);
        let folder = self.skills_dir.join(&safe);
        if !folder.exists() || is_symlink_path(&folder) {
            return false;
        }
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

        self.save_skill(
            &item.name,
            &item.title,
            &item.description,
            &item.trigger_conditions,
            &item.tags,
            &item.content,
        )
    }

    /// Hardened URL Skill Importer: HTTPS-only, SSRF private/loopback IP block, 0 redirects, 8s timeout, 512KB cap
    pub fn import_from_url(&self, raw_url: &str) -> Result<Skill, String> {
        let mut candidate = raw_url.trim().to_string();
        if candidate.starts_with("https://github.com/") && candidate.contains("/blob/") {
            candidate = candidate
                .replacen(
                    "https://github.com/",
                    "https://raw.githubusercontent.com/",
                    1,
                )
                .replacen("/blob/", "/", 1);
        }

        let validated_url = validate_public_https_url(&candidate)?;

        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(6))
            .timeout_read(Duration::from_secs(8))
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
            .take(512 * 1024)
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed reading response body: {e}"))?;

        let markdown = String::from_utf8_lossy(&buf).to_string();
        if markdown.trim().is_empty() {
            return Err("Remote Markdown file is empty".to_string());
        }

        let path_part = validated_url.split('?').next().unwrap_or(&validated_url);
        let fallback_name = path_part
            .split('/')
            .filter(|s| !s.is_empty())
            .next_back()
            .unwrap_or("imported-skill")
            .trim_end_matches(".md");

        let parsed = parse_skill_markdown(&markdown, fallback_name);
        let tags = if parsed.tags.is_empty() {
            vec!["imported".to_string(), "remote".to_string()]
        } else {
            parsed.tags
        };

        self.save_skill(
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
        )
    }

    /// Injects a skill into a target project for a specific agent ecosystem with symlink traversal checks
    pub fn inject_to_project(
        &self,
        project_path: &str,
        skill_name: &str,
        agent: AgentType,
    ) -> Result<(), String> {
        let skill = self
            .get_skill(skill_name)
            .ok_or_else(|| format!("Skill '{skill_name}' not found"))?;
        let proj = Path::new(project_path);
        if !proj.is_dir() || is_symlink_path(proj) {
            return Err("Target project directory does not exist or is a symlink".to_string());
        }

        let ecosystem_root = match agent {
            AgentType::Agy | AgentType::Custom => ".agents",
            AgentType::Claude => ".claude",
            AgentType::OpenCode => ".opencode",
            AgentType::Hermes => ".hermes",
        };

        let eco_dir = proj.join(ecosystem_root);
        let skills_root = eco_dir.join("skills");
        let dst_dir = skills_root.join(&skill.name);
        for ancestor in [&eco_dir, &skills_root, &dst_dir] {
            if ancestor.exists() && is_symlink_path(ancestor) {
                return Err("Refusing to inject skill through symlinked project path".to_string());
            }
        }

        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;

        let src_dir = Path::new(&skill.path);
        if let Ok(entries) = fs::read_dir(src_dir) {
            for entry in entries.flatten() {
                let ep = entry.path();
                if is_symlink_path(&ep) {
                    continue;
                }
                if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let dst_file = dst_dir.join(entry.file_name());
                    if !is_symlink_path(&dst_file) {
                        let _ = fs::copy(ep, dst_file);
                    }
                }
            }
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
        let clean_name = project_name.trim().trim_matches('.').to_string();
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
        let _ = atomic_write(&project_path.join(".gitignore"), gitignore.as_bytes());

        let pkg_slug = sanitize_slug(&clean_name);
        let html_safe = escape_html(&clean_name);
        let lit_safe = escape_code_literal(&clean_name);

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
                let _ = atomic_write(
                    &project_path.join("package.json"),
                    serde_json::to_string_pretty(&pkg).unwrap_or_default().as_bytes(),
                );
                let src = project_path.join("src");
                let _ = fs::create_dir_all(&src);
                let _ = atomic_write(
                    &src.join("App.tsx"),
                    format!("export default function App() {{\n  return (\n    <main style={{ padding: '2rem', fontFamily: 'system-ui, sans-serif' }}>\n      <h1>{html_safe}</h1>\n      <p>Scaffolded with Aqro Pure Rust Orchestrator.</p>\n    </main>\n  );\n}}\n").as_bytes(),
                );
                let _ = atomic_write(
                    &src.join("main.tsx"),
                    b"import React from 'react';\nimport ReactDOM from 'react-dom/client';\nimport App from './App';\n\nReactDOM.createRoot(document.getElementById('root')!).render(<App />);\n",
                );
                let _ = atomic_write(
                    &project_path.join("index.html"),
                    format!("<!DOCTYPE html>\n<html lang=\"en\">\n<head><meta charset=\"UTF-8\" /><title>{html_safe}</title></head>\n<body><div id=\"root\"></div><script type=\"module\" src=\"/src/main.tsx\"></script></body>\n</html>\n").as_bytes(),
                );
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
                let _ = atomic_write(
                    &project_path.join("package.json"),
                    serde_json::to_string_pretty(&pkg).unwrap_or_default().as_bytes(),
                );
                let src = project_path.join("src");
                let _ = fs::create_dir_all(&src);
                let _ = atomic_write(
                    &src.join("index.ts"),
                    format!("console.log('Starting {lit_safe}...');\n").as_bytes(),
                );
            }
            TemplateType::PythonFastApi => {
                let _ = atomic_write(
                    &project_path.join("requirements.txt"),
                    b"fastapi>=0.115.0\nuvicorn>=0.32.0\npydantic>=2.10.0\n",
                );
                let _ = atomic_write(
                    &project_path.join("main.py"),
                    format!("from fastapi import FastAPI\n\napp = FastAPI(title=\"{lit_safe}\")\n\n@app.get(\"/\")\ndef root():\n    return {{\"project\": \"{lit_safe}\", \"status\": \"ok\"}}\n").as_bytes(),
                );
            }
            TemplateType::RustCargo => {
                let cargo_toml = format!(
                    "[package]\nname = \"{pkg_slug}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n"
                );
                let _ = atomic_write(&project_path.join("Cargo.toml"), cargo_toml.as_bytes());
                let src = project_path.join("src");
                let _ = fs::create_dir_all(&src);
                let _ = atomic_write(
                    &src.join("main.rs"),
                    format!("fn main() {{\n    println!(\"Hello from {lit_safe}!\");\n}}\n").as_bytes(),
                );
            }
        }

        let mut git_cmd = Command::new("git");
        git_cmd.current_dir(&project_path).arg("init");
        apply_no_window(&mut git_cmd);
        let _ = git_cmd.output();

        let target_agents: Vec<AgentType> = if agents.is_empty() {
            vec![AgentType::Agy]
        } else {
            agents.to_vec()
        };
        let display_proj = base.join(&clean_name).to_string_lossy().to_string();
        for sk in skills {
            for &ag in &target_agents {
                let _ = self.inject_to_project(&display_proj, sk, ag);
            }
        }

        if !attached_prompts.is_empty() {
            let mut prompt_doc = format!("# {clean_name} — Attached Context & Prompts\n\n");
            for p in attached_prompts {
                prompt_doc.push_str(&format!(
                    "## {} ({})\n\n{}\n\n---\n\n",
                    p.title, p.category, p.content
                ));
            }
            let _ = atomic_write(
                &project_path.join("CONTEXT_PROMPTS.md"),
                prompt_doc.as_bytes(),
            );
        }

        let readme = project_path.join("README.md");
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
            let _ = atomic_write(
                &readme,
                format!(
                    "# {clean_name}\n\nScaffolded and orchestrated with **Aqro**.\n\n- Template: `{}`\n\n## Installed Agent Skills\n{skills_md}\n",
                    template.title()
                )
                .as_bytes(),
            );
        }

        Ok(display_proj)
    }
}

struct ParsedSkill {
    name: String,
    title: String,
    description: String,
    triggers: Vec<String>,
    tags: Vec<String>,
    body: String,
}

fn parse_skill_markdown(raw: &str, fallback_name: &str) -> ParsedSkill {
    let mut name = sanitize_slug(fallback_name);
    let mut title = fallback_name.to_string();
    let mut description = String::new();
    let mut triggers = Vec::new();
    let mut tags = Vec::new();
    let mut body = raw.to_string();

    if let Some(rest) = raw.strip_prefix("---") {
        if let Some(end_idx) = rest.find("\n---") {
            let fm = &rest[..end_idx];
            body = rest[end_idx + 4..].trim_start().to_string();
            for line in fm.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_lowercase();
                    let val = v.trim().trim_matches(['"', '\'']);
                    match key.as_str() {
                        "name" if !val.is_empty() => name = sanitize_slug(val),
                        "title" if !val.is_empty() => title = val.replace("\\\"", "\""),
                        "description" => description = val.replace("\\\"", "\""),
                        "triggers" | "triggerconditions" => {
                            triggers = parse_list_field(val);
                        }
                        "tags" => {
                            tags = parse_list_field(val);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    if title == fallback_name {
        if let Some(h1) = body.lines().find_map(|l| l.strip_prefix("# ")) {
            title = h1.trim().to_string();
        }
    }

    ParsedSkill {
        name,
        title,
        description,
        triggers,
        tags,
        body,
    }
}

fn parse_list_field(val: &str) -> Vec<String> {
    val.trim_matches(['[', ']'])
        .split(',')
        .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
        .filter(|s| !s.is_empty())
        .collect()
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
    format!(
        "---\nname: {name}\ntitle: \"{safe_title}\"\ndescription: \"{safe_desc}\"\ntriggers: [{trig_str}]\ntags: [{tag_str}]\n---\n\n{}\n",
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
