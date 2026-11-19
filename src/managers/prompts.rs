use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file};
use crate::types::SavedPrompt;

const MAX_IMPORT_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_TEMPLATE_FILE_BYTES: usize = 64 * 1024;

/// Heuristic token estimator (~4 chars per token) for context budget badges.
pub fn estimate_tokens(text: &str) -> usize {
    if text.trim().is_empty() {
        return 0;
    }
    text.chars().count().div_ceil(4).max(1)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TemplateToken {
    Branch,
    Worktree,
    Cwd,
    GitStatus,
    Diff { mode: String },
    File(Option<String>),
    Selection,
    Clipboard,
    Agent,
    Profile,
    Input {
        name: String,
        label: String,
        default: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct PromptContext {
    pub cwd: String,
    pub branch: String,
    pub worktree: String,
    pub git_status: String,
    pub diff: String,
    pub active_file_content: String,
    pub selection: String,
    pub clipboard: String,
    pub agent: String,
    pub profile: String,
    pub inputs: HashMap<String, String>,
}

fn parse_single_token(raw_inner: &str) -> Option<TemplateToken> {
    let trimmed = raw_inner.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "branch" => Some(TemplateToken::Branch),
        "worktree" => Some(TemplateToken::Worktree),
        "cwd" | "repo_root" => Some(TemplateToken::Cwd),
        "git_status" | "status" => Some(TemplateToken::GitStatus),
        "diff" => Some(TemplateToken::Diff {
            mode: String::new(),
        }),
        "file" => Some(TemplateToken::File(None)),
        "selection" => Some(TemplateToken::Selection),
        "clipboard" => Some(TemplateToken::Clipboard),
        "agent" => Some(TemplateToken::Agent),
        "profile" => Some(TemplateToken::Profile),
        _ if lower.starts_with("diff:") => Some(TemplateToken::Diff {
            mode: trimmed[5..].trim().to_string(),
        }),
        _ if lower.starts_with("file:") => {
            let p = trimmed[5..].trim();
            Some(TemplateToken::File(if p.is_empty() {
                None
            } else {
                Some(p.to_string())
            }))
        }
        _ if lower.starts_with("input:") => {
            let spec = trimmed[6..].trim();
            let mut parts = spec.split('|');
            let name = parts.next()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let mut label = String::new();
            let mut default = String::new();
            for part in parts {
                let p = part.trim();
                let p_low = p.to_ascii_lowercase();
                if p_low.starts_with("label=") {
                    label = p[6..].trim().to_string();
                } else if p_low.starts_with("default=") {
                    default = p[8..].trim().to_string();
                }
            }
            if label.is_empty() {
                label = name.clone();
            }
            Some(TemplateToken::Input {
                name,
                label,
                default,
            })
        }
        _ => None,
    }
}

/// Scans `template` in a single pass and returns distinct placeholders in first-seen order.
pub fn parse_placeholders(template: &str) -> Vec<TemplateToken> {
    let mut out = Vec::new();
    let mut seen: HashSet<TemplateToken> = HashSet::new();
    let mut pos = 0usize;

    while let Some(rel_start) = template[pos..].find("{{") {
        let start = pos + rel_start;
        let after_open = start + 2;
        let Some(rel_end) = template[after_open..].find("}}") else {
            break;
        };
        let end = after_open + rel_end;
        let inner = &template[after_open..end];
        if inner.contains('\n') || inner.contains('\r') || inner.contains("{{") {
            pos = after_open;
            continue;
        }
        if let Some(tok) = parse_single_token(inner) {
            if seen.insert(tok.clone()) {
                out.push(tok);
            }
        }
        pos = end + 2;
    }
    out
}

fn read_confined_template_file(cwd: &str, rel_path: &str) -> Option<String> {
    let cwd_trimmed = cwd.trim();
    let rel_trimmed = rel_path.trim();
    if cwd_trimmed.is_empty() || rel_trimmed.is_empty() {
        return None;
    }

    let rel = Path::new(rel_trimmed);
    if rel.is_absolute() {
        return None;
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    let base = Path::new(cwd_trimmed);
    let canon_base = base.canonicalize().ok()?;
    let joined = base.join(rel);
    if fs::symlink_metadata(&joined)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(true)
    {
        return None;
    }
    let canon_target = joined.canonicalize().ok()?;
    if !canon_target.starts_with(&canon_base) || !canon_target.is_file() {
        return None;
    }

    let file = fs::File::open(&canon_target).ok()?;
    let mut buf = Vec::new();
    file.take((MAX_TEMPLATE_FILE_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;

    let truncated = buf.len() > MAX_TEMPLATE_FILE_BYTES;
    if truncated {
        buf.truncate(MAX_TEMPLATE_FILE_BYTES);
        while !buf.is_empty() && std::str::from_utf8(&buf).is_err() {
            buf.pop();
        }
    }
    let text = String::from_utf8(buf).ok()?;
    if text.contains('\0') {
        return None;
    }
    if truncated {
        Some(format!(
            "{text}\n... [truncated at {} KB]",
            MAX_TEMPLATE_FILE_BYTES / 1024
        ))
    } else {
        Some(text)
    }
}

/// Non-recursive single-pass template renderer.
/// Substituted values are copied verbatim and never re-scanned for `{{...}}` tokens.
pub fn render_template(template: &str, ctx: &PromptContext) -> String {
    let mut out = String::with_capacity(template.len());
    let mut pos = 0usize;

    while let Some(rel_start) = template[pos..].find("{{") {
        let start = pos + rel_start;
        let after_open = start + 2;
        let Some(rel_end) = template[after_open..].find("}}") else {
            break;
        };
        let end = after_open + rel_end;
        let inner = &template[after_open..end];
        if inner.contains('\n') || inner.contains('\r') || inner.contains("{{") {
            out.push_str(&template[pos..after_open]);
            pos = after_open;
            continue;
        }

        if let Some(tok) = parse_single_token(inner) {
            out.push_str(&template[pos..start]);
            match tok {
                TemplateToken::Branch => out.push_str(&ctx.branch),
                TemplateToken::Worktree => out.push_str(&ctx.worktree),
                TemplateToken::Cwd => out.push_str(&ctx.cwd),
                TemplateToken::GitStatus => out.push_str(&ctx.git_status),
                TemplateToken::Diff { .. } => out.push_str(&ctx.diff),
                TemplateToken::File(None) => out.push_str(&ctx.active_file_content),
                TemplateToken::File(Some(rel)) => {
                    let key = format!("file:{rel}");
                    if let Some(overridden) = ctx.inputs.get(&key) {
                        out.push_str(overridden);
                    } else if let Some(contents) = read_confined_template_file(&ctx.cwd, &rel) {
                        out.push_str(&contents);
                    }
                }
                TemplateToken::Selection => out.push_str(&ctx.selection),
                TemplateToken::Clipboard => out.push_str(&ctx.clipboard),
                TemplateToken::Agent => out.push_str(&ctx.agent),
                TemplateToken::Profile => out.push_str(&ctx.profile),
                TemplateToken::Input { name, default, .. } => {
                    let val = ctx
                        .inputs
                        .get(&name)
                        .filter(|v| !v.is_empty())
                        .cloned()
                        .unwrap_or(default);
                    out.push_str(&val);
                }
            }
        } else {
            out.push_str(&template[pos..end + 2]);
        }
        pos = end + 2;
    }

    out.push_str(&template[pos..]);
    out
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in tags {
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        if seen.insert(lower) {
            out.push(t.to_string());
        }
    }
    out
}

pub struct PromptVaultManager {
    prompts_file: PathBuf,
    scratchpad_file: PathBuf,
    prompts: Vec<SavedPrompt>,
}

impl PromptVaultManager {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_dir(aqro_home())
    }

    pub fn with_dir(home: PathBuf) -> Self {
        let _ = fs::create_dir_all(&home);
        let prompts_file = home.join("prompts.json");
        let scratchpad_file = home.join("scratchpad.md");
        let mut mgr = Self {
            prompts_file,
            scratchpad_file,
            prompts: Vec::new(),
        };
        mgr.load();
        mgr
    }

    fn load(&mut self) {
        if !self.prompts_file.exists() {
            self.seed_defaults();
            return;
        }
        match fs::read(&self.prompts_file) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(raw) => match serde_json::from_str::<Vec<SavedPrompt>>(&raw) {
                    Ok(parsed) => {
                        self.prompts = parsed;
                    }
                    Err(_) => {
                        backup_corrupt_file(&self.prompts_file);
                        self.seed_defaults();
                    }
                },
                Err(_) => {
                    backup_corrupt_file(&self.prompts_file);
                    self.seed_defaults();
                }
            },
            Err(_) => {
                // Do not overwrite prompts.json on transient read/lock errors
            }
        }
    }

    fn seed_defaults(&mut self) {
        let now = Utc::now().timestamp_millis();
        self.prompts = vec![
            SavedPrompt {
                id: "prompt-bug-diagnosis".to_string(),
                title: "Root-Cause Bug Diagnosis".to_string(),
                category: "Debugging".to_string(),
                content: "Diagnose and fix the bug in this codebase:\n1. Reproduce and identify the root cause with minimal reproduction steps.\n2. Check for race conditions, unhandled errors, memory leaks, or type mismatches.\n3. Formulate a clean fix following SOLID principles.\n4. Run verification tests and confirm all edge cases are resolved.".to_string(),
                tags: vec!["bug".to_string(), "root-cause".to_string()],
                auto_submit: false,
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-security-audit".to_string(),
                title: "OWASP & Security Audit".to_string(),
                category: "Security".to_string(),
                content: "Perform a comprehensive security audit on this codebase:\n1. Audit against OWASP Top 10 (SSRF, SQLi, Command Injection, Path Traversal, XSS, CSRF).\n2. Scan for hardcoded secrets, tokens, or unvalidated inputs.\n3. Review authentication, authorization, and privilege boundaries.\n4. Provide concrete remediations with minimal diffs.".to_string(),
                tags: vec!["security".to_string(), "owasp".to_string()],
                auto_submit: false,
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-performance-opt".to_string(),
                title: "Performance & Latency Optimization".to_string(),
                category: "Performance".to_string(),
                content: "Analyze and optimize performance for high throughput and low latency:\n1. Profile CPU/memory hotspots, allocations, lock contention, and I/O bottlenecks.\n2. Introduce batching, caching, or zero-copy data paths where impactful.\n3. Eliminate redundant work on hot paths.\n4. Verify correctness and measure before/after improvements.".to_string(),
                tags: vec!["performance".to_string(), "latency".to_string()],
                auto_submit: false,
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-tdd-suite".to_string(),
                title: "TDD Unit & Integration Suite".to_string(),
                category: "Testing".to_string(),
                content: "Implement comprehensive unit and integration test coverage using TDD:\n1. Write failing tests covering happy paths, error paths, and boundary edge cases.\n2. Implement clean minimal production code to pass all assertions.\n3. Refactor while keeping tests green and deterministic.".to_string(),
                tags: vec!["testing".to_string(), "tdd".to_string()],
                auto_submit: false,
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-clean-refactor".to_string(),
                title: "Clean Architecture & SOLID Refactor".to_string(),
                category: "Architecture".to_string(),
                content: "Refactor this module adhering to Clean Architecture and SOLID principles:\n1. Decompose monolithic modules into focused single-responsibility units.\n2. Enforce clear domain boundaries and strict type safety.\n3. Preserve 100% behavioral backward compatibility.".to_string(),
                tags: vec!["architecture".to_string(), "refactor".to_string()],
                auto_submit: false,
                created_at: now,
                updated_at: now,
            },
        ];
        self.save_prompts();
    }

    fn save_prompts(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.prompts) {
            let _ = atomic_write(&self.prompts_file, json.as_bytes());
        }
    }

    pub fn list_prompts(&self) -> Vec<SavedPrompt> {
        self.prompts.clone()
    }

    #[allow(dead_code)]
    pub fn estimate_tokens(text: &str) -> usize {
        estimate_tokens(text)
    }

    #[allow(dead_code)]
    pub fn parse_placeholders(template: &str) -> Vec<TemplateToken> {
        parse_placeholders(template)
    }

    #[allow(dead_code)]
    pub fn render_template(template: &str, ctx: &PromptContext) -> String {
        render_template(template, ctx)
    }

    #[allow(dead_code)]
    pub fn try_create_prompt(
        &mut self,
        title: &str,
        category: &str,
        content: &str,
        tags: Vec<String>,
    ) -> Result<SavedPrompt, String> {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err("Prompt title cannot be empty".to_string());
        }
        if content.trim().is_empty() {
            return Err("Prompt content cannot be empty".to_string());
        }
        let now = Utc::now().timestamp_millis();
        let item = SavedPrompt {
            id: format!("prompt-{}", uuid::Uuid::new_v4().simple()),
            title: clean_title.to_string(),
            category: if category.trim().is_empty() {
                "Custom".to_string()
            } else {
                category.trim().to_string()
            },
            content: content.to_string(),
            tags: normalize_tags(tags),
            auto_submit: false,
            created_at: now,
            updated_at: now,
        };
        self.prompts.insert(0, item.clone());
        self.save_prompts();
        Ok(item)
    }

    pub fn create_prompt(
        &mut self,
        title: &str,
        category: &str,
        content: &str,
        tags: Vec<String>,
    ) -> SavedPrompt {
        match self.try_create_prompt(title, category, content, tags.clone()) {
            Ok(item) => item,
            Err(_) => {
                let now = Utc::now().timestamp_millis();
                SavedPrompt {
                    id: String::new(),
                    title: title.trim().to_string(),
                    category: if category.trim().is_empty() {
                        "Custom".to_string()
                    } else {
                        category.trim().to_string()
                    },
                    content: content.to_string(),
                    tags: normalize_tags(tags),
                    auto_submit: false,
                    created_at: now,
                    updated_at: now,
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn set_auto_submit(&mut self, id: &str, auto_submit: bool) -> bool {
        if let Some(p) = self.prompts.iter_mut().find(|p| p.id == id) {
            p.auto_submit = auto_submit;
            p.updated_at = Utc::now().timestamp_millis();
            self.save_prompts();
            true
        } else {
            false
        }
    }

    pub fn update_prompt(
        &mut self,
        id: &str,
        title: &str,
        category: &str,
        content: &str,
        tags: Vec<String>,
    ) -> bool {
        let clean_title = title.trim();
        if clean_title.is_empty() || content.trim().is_empty() {
            return false;
        }
        if let Some(p) = self.prompts.iter_mut().find(|p| p.id == id) {
            p.title = clean_title.to_string();
            p.category = if category.trim().is_empty() {
                "Custom".to_string()
            } else {
                category.trim().to_string()
            };
            p.content = content.to_string();
            p.tags = normalize_tags(tags);
            p.updated_at = Utc::now().timestamp_millis();
            self.save_prompts();
            true
        } else {
            false
        }
    }

    pub fn delete_prompt(&mut self, id: &str) -> bool {
        let before = self.prompts.len();
        self.prompts.retain(|p| p.id != id);
        if self.prompts.len() != before {
            self.save_prompts();
            true
        } else {
            false
        }
    }

    pub fn export_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.prompts)
            .map_err(|e| format!("Failed exporting prompts to JSON: {e}"))
    }

    pub fn import_json(&mut self, json: &str) -> Result<usize, String> {
        if json.trim().is_empty() {
            return Err("Import JSON payload is empty".to_string());
        }
        if json.len() > MAX_IMPORT_JSON_BYTES {
            return Err("Import JSON payload exceeds 4 MB limit".to_string());
        }
        let parsed: Vec<SavedPrompt> = serde_json::from_str(json)
            .map_err(|e| format!("Invalid Prompt Vault JSON: {e}"))?;

        let now = Utc::now().timestamp_millis();
        let mut to_add = Vec::new();
        let mut seen_ids: HashSet<String> = self.prompts.iter().map(|p| p.id.clone()).collect();

        for mut item in parsed {
            let clean_title = item.title.trim().to_string();
            if clean_title.is_empty() || item.content.trim().is_empty() {
                return Err("Imported prompt contains an empty title or content".to_string());
            }
            item.title = clean_title;
            item.category = if item.category.trim().is_empty() {
                "Custom".to_string()
            } else {
                item.category.trim().to_string()
            };
            item.tags = normalize_tags(item.tags);

            if let Some(existing) = self.prompts.iter().find(|p| {
                (!item.id.trim().is_empty() && p.id == item.id)
                    && p.title == item.title
                    && p.content == item.content
            }) {
                let _ = existing;
                continue;
            }

            let raw_id = item.id.trim().to_string();
            item.id = if raw_id.is_empty() || seen_ids.contains(&raw_id) {
                format!("prompt-{}", uuid::Uuid::new_v4().simple())
            } else {
                raw_id
            };
            seen_ids.insert(item.id.clone());

            if item.created_at <= 0 {
                item.created_at = now;
            }
            if item.updated_at <= 0 {
                item.updated_at = now;
            }
            to_add.push(item);
        }

        let count = to_add.len();
        if count > 0 {
            for item in to_add.into_iter().rev() {
                self.prompts.insert(0, item);
            }
            self.save_prompts();
        }
        Ok(count)
    }

    pub fn load_scratchpad(&self) -> String {
        if !self.scratchpad_file.exists() {
            return String::new();
        }
        match fs::read(&self.scratchpad_file) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    backup_corrupt_file(&self.scratchpad_file);
                    String::new()
                }
            },
            Err(_) => String::new(),
        }
    }

    pub fn try_save_scratchpad(&self, content: &str) -> Result<(), String> {
        atomic_write(&self.scratchpad_file, content.as_bytes())
    }

    #[allow(dead_code)]
    pub fn save_scratchpad(&self, content: &str) {
        let _ = self.try_save_scratchpad(content);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_tokens_scales_cleanly() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("   \n\t "), 0);
        assert_eq!(estimate_tokens("hi"), 1);
        assert_eq!(estimate_tokens("12345678"), 2);
        assert!(estimate_tokens("Refactor auth middleware cleanly") >= 7);
    }

    #[test]
    fn parse_placeholders_extracts_all_variants_without_duplicates() {
        let tpl = "Branch {{branch}} on {{worktree}} in {{cwd}}:\n\
                   {{git_status}}\n{{diff:staged}}\n{{file}}\n{{file:src/main.rs}}\n\
                   Sel: {{selection}} Clip: {{clipboard}} Agent: {{agent}} Prof: {{profile}}\n\
                   Mod: {{input:module|label=Target Module|default=auth}}\n\
                   Repeat: {{branch}} Unknown: {{not_a_token}}";
        let tokens = parse_placeholders(tpl);
        assert_eq!(
            tokens,
            vec![
                TemplateToken::Branch,
                TemplateToken::Worktree,
                TemplateToken::Cwd,
                TemplateToken::GitStatus,
                TemplateToken::Diff {
                    mode: "staged".to_string()
                },
                TemplateToken::File(None),
                TemplateToken::File(Some("src/main.rs".to_string())),
                TemplateToken::Selection,
                TemplateToken::Clipboard,
                TemplateToken::Agent,
                TemplateToken::Profile,
                TemplateToken::Input {
                    name: "module".to_string(),
                    label: "Target Module".to_string(),
                    default: "auth".to_string(),
                },
            ]
        );
    }

    #[test]
    fn render_template_is_single_pass_non_recursive_and_confines_file_reads() {
        let tmp = std::env::temp_dir().join(format!(
            "aqro_prompt_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(tmp.join("src").join("mod.rs"), "pub fn ok() {}").unwrap();

        let mut inputs = HashMap::new();
        inputs.insert("target".to_string(), "payments".to_string());

        let ctx = PromptContext {
            cwd: tmp.to_string_lossy().to_string(),
            branch: "feat/security".to_string(),
            worktree: "wt-sec".to_string(),
            git_status: "M src/mod.rs".to_string(),
            // Contains template syntax intentionally — MUST NOT be re-expanded!
            diff: "+ let x = \"{{branch}} {{input:target}}\";".to_string(),
            active_file_content: "active {{clipboard}}".to_string(),
            selection: "fn main()".to_string(),
            clipboard: "SHOULD_NOT_APPEAR_IN_FILE".to_string(),
            agent: "claude".to_string(),
            profile: "work".to_string(),
            inputs,
        };

        let rendered = render_template(
            "Br={{branch}} Wt={{worktree}} Ag={{agent}}/{{profile}}\n\
             Diff={{diff}}\n\
             Active={{file}}\n\
             Safe={{file:src/mod.rs}}\n\
             Blocked={{file:../outside.txt}}\n\
             In1={{input:target|default=core}} In2={{input:missing|default=fallback}}\n\
             Keep={{unknown_brace}}",
            &ctx,
        );

        assert!(rendered.contains("Br=feat/security Wt=wt-sec Ag=claude/work"));
        assert!(rendered.contains("Diff=+ let x = \"{{branch}} {{input:target}}\";"));
        assert!(rendered.contains("Active=active {{clipboard}}"));
        assert!(!rendered.contains("SHOULD_NOT_APPEAR_IN_FILE"));
        assert!(rendered.contains("Safe=pub fn ok() {}"));
        assert!(rendered.contains("Blocked=\n"));
        assert!(rendered.contains("In1=payments In2=fallback"));
        assert!(rendered.contains("Keep={{unknown_brace}}"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
