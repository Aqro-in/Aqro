use chrono::Utc;
use std::fs;
use std::path::PathBuf;

use crate::managers::{aqro_home, atomic_write, backup_corrupt_file};
use crate::types::SavedPrompt;

pub struct PromptVaultManager {
    prompts_file: PathBuf,
    scratchpad_file: PathBuf,
    prompts: Vec<SavedPrompt>,
}

impl PromptVaultManager {
    pub fn new() -> Self {
        let home = aqro_home();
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
        if self.prompts_file.exists() {
            if let Ok(raw) = fs::read_to_string(&self.prompts_file) {
                match serde_json::from_str::<Vec<SavedPrompt>>(&raw) {
                    Ok(parsed) => self.prompts = parsed,
                    Err(_) => backup_corrupt_file(&self.prompts_file),
                }
            }
        }
        if self.prompts.is_empty() {
            self.seed_defaults();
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
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-security-audit".to_string(),
                title: "OWASP & Security Audit".to_string(),
                category: "Security".to_string(),
                content: "Perform a comprehensive security audit on this codebase:\n1. Audit against OWASP Top 10 (SSRF, SQLi, Command Injection, Path Traversal, XSS, CSRF).\n2. Scan for hardcoded secrets, tokens, or unvalidated inputs.\n3. Review authentication, authorization, and privilege boundaries.\n4. Provide concrete remediations with minimal diffs.".to_string(),
                tags: vec!["security".to_string(), "owasp".to_string()],
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-performance-opt".to_string(),
                title: "Performance & Latency Optimization".to_string(),
                category: "Performance".to_string(),
                content: "Analyze and optimize performance for high throughput and low latency:\n1. Profile CPU/memory hotspots, allocations, lock contention, and I/O bottlenecks.\n2. Introduce batching, caching, or zero-copy data paths where impactful.\n3. Eliminate redundant work on hot paths.\n4. Verify correctness and measure before/after improvements.".to_string(),
                tags: vec!["performance".to_string(), "latency".to_string()],
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-tdd-suite".to_string(),
                title: "TDD Unit & Integration Suite".to_string(),
                category: "Testing".to_string(),
                content: "Implement comprehensive unit and integration test coverage using TDD:\n1. Write failing tests covering happy paths, error paths, and boundary edge cases.\n2. Implement clean minimal production code to pass all assertions.\n3. Refactor while keeping tests green and deterministic.".to_string(),
                tags: vec!["testing".to_string(), "tdd".to_string()],
                created_at: now,
                updated_at: now,
            },
            SavedPrompt {
                id: "prompt-clean-refactor".to_string(),
                title: "Clean Architecture & SOLID Refactor".to_string(),
                category: "Architecture".to_string(),
                content: "Refactor this module adhering to Clean Architecture and SOLID principles:\n1. Decompose monolithic modules into focused single-responsibility units.\n2. Enforce clear domain boundaries and strict type safety.\n3. Preserve 100% behavioral backward compatibility.".to_string(),
                tags: vec!["architecture".to_string(), "refactor".to_string()],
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

    pub fn create_prompt(
        &mut self,
        title: &str,
        category: &str,
        content: &str,
        tags: Vec<String>,
    ) -> SavedPrompt {
        let now = Utc::now().timestamp_millis();
        let item = SavedPrompt {
            id: format!("prompt-{}", uuid::Uuid::new_v4().simple()),
            title: title.trim().to_string(),
            category: if category.trim().is_empty() {
                "Custom".to_string()
            } else {
                category.trim().to_string()
            },
            content: content.to_string(),
            tags,
            created_at: now,
            updated_at: now,
        };
        self.prompts.insert(0, item.clone());
        self.save_prompts();
        item
    }

    pub fn update_prompt(
        &mut self,
        id: &str,
        title: &str,
        category: &str,
        content: &str,
        tags: Vec<String>,
    ) -> bool {
        if let Some(p) = self.prompts.iter_mut().find(|p| p.id == id) {
            p.title = title.trim().to_string();
            p.category = if category.trim().is_empty() {
                "Custom".to_string()
            } else {
                category.trim().to_string()
            };
            p.content = content.to_string();
            p.tags = tags;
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

    pub fn load_scratchpad(&self) -> String {
        fs::read_to_string(&self.scratchpad_file).unwrap_or_default()
    }

    pub fn save_scratchpad(&self, content: &str) {
        let _ = atomic_write(&self.scratchpad_file, content.as_bytes());
    }
}
