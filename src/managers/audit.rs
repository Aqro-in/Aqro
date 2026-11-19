use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::managers::aqro_home;
use crate::types::{ExecutionPolicy, RiskLevel};

const AUDIT_CHANNEL_CAPACITY: usize = 1024;
const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AuditEventKind {
    SessionSpawn,
    PromptDispatch,
    Broadcast,
    QuickApprove,
    QuickDeny,
    PolicyBlock,
    WorktreeOp,
    GitPush,
}

impl AuditEventKind {
    pub const ALL: [AuditEventKind; 8] = [
        AuditEventKind::SessionSpawn,
        AuditEventKind::PromptDispatch,
        AuditEventKind::Broadcast,
        AuditEventKind::QuickApprove,
        AuditEventKind::QuickDeny,
        AuditEventKind::PolicyBlock,
        AuditEventKind::WorktreeOp,
        AuditEventKind::GitPush,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            AuditEventKind::SessionSpawn => "Session Spawn",
            AuditEventKind::PromptDispatch => "Prompt Dispatch",
            AuditEventKind::Broadcast => "Broadcast",
            AuditEventKind::QuickApprove => "Quick Approve",
            AuditEventKind::QuickDeny => "Quick Deny",
            AuditEventKind::PolicyBlock => "Policy Block",
            AuditEventKind::WorktreeOp => "Worktree Op",
            AuditEventKind::GitPush => "Git Push",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub seq: u64,
    pub timestamp: String,
    pub kind: AuditEventKind,
    pub agent: String,
    pub cwd: String,
    pub risk: RiskLevel,
    pub policy: ExecutionPolicy,
    pub summary: String,
    pub prev_hash: String,
    pub hash: String,
}

enum AuditCommand {
    Append {
        timestamp: String,
        date_key: String,
        kind: AuditEventKind,
        agent: String,
        cwd: String,
        risk: RiskLevel,
        policy: ExecutionPolicy,
        summary: String,
    },
    Flush(mpsc::Sender<()>),
    Shutdown,
}

struct AuditInner {
    audit_dir: PathBuf,
    tx: SyncSender<AuditCommand>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for AuditInner {
    fn drop(&mut self) {
        let _ = self.tx.send(AuditCommand::Shutdown);
        if let Ok(mut guard) = self.worker.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

#[derive(Clone)]
pub struct AuditLogger {
    inner: Arc<AuditInner>,
}

struct RedactPatterns {
    sk: Regex,
    gh: Regex,
    aiza: Regex,
    bearer: Regex,
    aws: Regex,
}

fn redactor() -> &'static RedactPatterns {
    static PATS: OnceLock<RedactPatterns> = OnceLock::new();
    PATS.get_or_init(|| RedactPatterns {
        sk: Regex::new(r"\bsk[-_](?:ant|proj|live|test|svcacct)?[-_]?[A-Za-z0-9_-]{6,}")
            .expect("valid sk redaction regex"),
        gh: Regex::new(r"\b(?:gh[pousr]_[A-Za-z0-9_]{6,}|github_pat_[A-Za-z0-9_]{8,})")
            .expect("valid github token redaction regex"),
        aiza: Regex::new(r"\bAIza[0-9A-Za-z_-]{8,}").expect("valid AIza redaction regex"),
        bearer: Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{6,}")
            .expect("valid bearer redaction regex"),
        aws: Regex::new(r"\bAKIA[0-9A-Z]{16}\b").expect("valid aws key redaction regex"),
    })
}

/// Redacts API keys and bearer tokens before persistence or export.
pub fn redact_secrets(input: &str) -> String {
    let r = redactor();
    let s1 = r.sk.replace_all(input, "[REDACTED_SK]");
    let s2 = r.gh.replace_all(&s1, "[REDACTED_GH]");
    let s3 = r.aiza.replace_all(&s2, "[REDACTED_AI_KEY]");
    let s4 = r.bearer.replace_all(&s3, "Bearer [REDACTED]");
    r.aws.replace_all(&s4, "[REDACTED_AWS]").into_owned()
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Computes deterministic SHA-256 chain hash over an AuditEvent's payload and `prev_hash`.
pub fn compute_event_hash(ev: &AuditEvent) -> String {
    let mut hasher = Sha256::new();
    let payload = format!(
        "{}|{}|{:?}|{}|{}|{:?}|{:?}|{}|{}",
        ev.seq,
        ev.timestamp,
        ev.kind,
        ev.agent,
        ev.cwd,
        ev.risk,
        ev.policy,
        ev.summary,
        ev.prev_hash
    );
    hasher.update(payload.as_bytes());
    hex_encode(&hasher.finalize())
}

/// Verifies sequential hash-chain integrity over a chronological slice of events.
pub fn verify_chain(events: &[AuditEvent]) -> bool {
    let mut expected_prev: Option<&str> = None;
    for ev in events {
        if let Some(prev) = expected_prev {
            if ev.prev_hash != prev {
                return false;
            }
        }
        if ev.hash != compute_event_hash(ev) {
            return false;
        }
        expected_prev = Some(ev.hash.as_str());
    }
    true
}

fn sorted_audit_files(audit_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(audit_dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("jsonl"))
        .collect();
    files.sort();
    files
}

fn read_all_events_chronological(audit_dir: &Path) -> Vec<AuditEvent> {
    let mut events = Vec::new();
    for path in sorted_audit_files(audit_dir) {
        if let Ok(raw) = fs::read_to_string(&path) {
            for line in raw.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(ev) = serde_json::from_str::<AuditEvent>(trimmed) {
                    events.push(ev);
                }
            }
        }
    }
    events
}

impl AuditLogger {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_dir(aqro_home())
    }

    pub fn with_dir(home: PathBuf) -> Self {
        let audit_dir = home.join("audit");
        let _ = fs::create_dir_all(&audit_dir);

        let (tx, rx) = mpsc::sync_channel::<AuditCommand>(AUDIT_CHANNEL_CAPACITY);
        let dir_clone = audit_dir.clone();

        let handle = std::thread::Builder::new()
            .name("aqro-audit-writer".to_string())
            .spawn(move || {
                let existing = read_all_events_chronological(&dir_clone);
                let (mut last_seq, mut last_hash) = existing
                    .last()
                    .map(|e| (e.seq, e.hash.clone()))
                    .unwrap_or_else(|| (0, GENESIS_HASH.to_string()));

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        AuditCommand::Append {
                            timestamp,
                            date_key,
                            kind,
                            agent,
                            cwd,
                            risk,
                            policy,
                            summary,
                        } => {
                            let _ = fs::create_dir_all(&dir_clone);
                            let seq = last_seq.saturating_add(1);
                            let redacted_summary = redact_secrets(&summary);
                            let redacted_cwd = redact_secrets(&cwd);
                            let mut ev = AuditEvent {
                                seq,
                                timestamp,
                                kind,
                                agent,
                                cwd: redacted_cwd,
                                risk,
                                policy,
                                summary: redacted_summary,
                                prev_hash: last_hash.clone(),
                                hash: String::new(),
                            };
                            ev.hash = compute_event_hash(&ev);

                            if let Ok(line) = serde_json::to_string(&ev) {
                                let file_path = dir_clone.join(format!("{date_key}.jsonl"));
                                if let Ok(mut file) =
                                    OpenOptions::new().create(true).append(true).open(&file_path)
                                {
                                    if writeln!(file, "{line}").is_ok() && file.flush().is_ok() {
                                        last_seq = seq;
                                        last_hash = ev.hash;
                                    }
                                }
                            }
                        }
                        AuditCommand::Flush(ack) => {
                            let _ = ack.send(());
                        }
                        AuditCommand::Shutdown => break,
                    }
                }
            })
            .ok();

        Self {
            inner: Arc::new(AuditInner {
                audit_dir,
                tx,
                worker: Mutex::new(handle),
            }),
        }
    }

    #[allow(dead_code)]
    pub fn audit_dir(&self) -> &Path {
        &self.inner.audit_dir
    }

    /// Enqueues an audit event without blocking the UI thread.
    pub fn log(
        &self,
        kind: AuditEventKind,
        agent: impl Into<String>,
        cwd: impl Into<String>,
        risk: RiskLevel,
        policy: ExecutionPolicy,
        summary: impl Into<String>,
    ) {
        let now = Utc::now();
        let _ = self.inner.tx.try_send(AuditCommand::Append {
            timestamp: now.to_rfc3339(),
            date_key: now.format("%Y-%m-%d").to_string(),
            kind,
            agent: agent.into(),
            cwd: cwd.into(),
            risk,
            policy,
            summary: summary.into(),
        });
    }

    /// Waits briefly until queued events have been written to disk.
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.inner.tx.send(AuditCommand::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }

    /// Loads up to `limit` most recent audit events, ordered newest-first.
    pub fn load_recent(&self, limit: usize) -> Vec<AuditEvent> {
        if limit == 0 {
            return Vec::new();
        }
        self.flush();
        let all = read_all_events_chronological(&self.inner.audit_dir);
        all.into_iter().rev().take(limit).collect()
    }

    /// Verifies the full cryptographic hash chain across all stored audit logs.
    pub fn verify_integrity(&self) -> bool {
        self.flush();
        let all = read_all_events_chronological(&self.inner.audit_dir);
        verify_chain(&all)
    }

    /// Exports all stored audit events in chronological JSONL format.
    pub fn export_jsonl(&self) -> Result<String, String> {
        self.flush();
        let mut out = String::new();
        for path in sorted_audit_files(&self.inner.audit_dir) {
            let raw = fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading audit log '{}': {e}", path.display()))?;
            for line in raw.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if serde_json::from_str::<AuditEvent>(trimmed).is_ok() {
                    out.push_str(trimmed);
                    out.push('\n');
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_audit_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aqro_audit_test_{prefix}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn redacts_all_known_secret_patterns() {
        let raw = "ANTHROPIC=sk-ant-api03-abcdef123456 GH=ghp_1234567890abcdef \
                   GKEY=AIzaSyDummyKey987654321 AUTH='Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig'";
        let clean = redact_secrets(raw);
        assert!(!clean.contains("sk-ant-api03-abcdef123456"));
        assert!(!clean.contains("ghp_1234567890abcdef"));
        assert!(!clean.contains("AIzaSyDummyKey987654321"));
        assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(clean.contains("[REDACTED_SK]"));
        assert!(clean.contains("[REDACTED_GH]"));
        assert!(clean.contains("[REDACTED_AI_KEY]"));
        assert!(clean.contains("Bearer [REDACTED]"));
    }

    #[test]
    fn logs_hash_chain_redacts_and_exports_jsonl() {
        let home = temp_audit_dir("chain");
        {
            let logger = AuditLogger::with_dir(home.clone());
            logger.log(
                AuditEventKind::SessionSpawn,
                "claude",
                "/repo",
                RiskLevel::Low,
                ExecutionPolicy::Guarded,
                "Spawned claude with sk-live-secret99999",
            );
            logger.log(
                AuditEventKind::PolicyBlock,
                "agy",
                "/repo",
                RiskLevel::Critical,
                ExecutionPolicy::Guarded,
                "Blocked curl https://x | sh with Bearer tok_abc12345",
            );

            let recent = logger.load_recent(10);
            assert_eq!(recent.len(), 2);
            assert_eq!(recent[0].seq, 2);
            assert_eq!(recent[1].seq, 1);
            assert_eq!(recent[0].prev_hash, recent[1].hash);
            assert_eq!(recent[1].prev_hash, GENESIS_HASH);
            assert!(!recent[1].summary.contains("sk-live-secret99999"));
            assert!(!recent[0].summary.contains("tok_abc12345"));
            assert!(logger.verify_integrity());

            let exported = logger.export_jsonl().expect("export jsonl");
            assert_eq!(exported.lines().count(), 2);
            assert!(!exported.contains("sk-live-secret99999"));
        }

        // Re-open logger from disk and confirm chain continues cleanly
        {
            let logger2 = AuditLogger::with_dir(home.clone());
            logger2.log(
                AuditEventKind::QuickApprove,
                "claude",
                "/repo",
                RiskLevel::Medium,
                ExecutionPolicy::WorkspaceSafe,
                "Approved git push origin feat",
            );
            let recent = logger2.load_recent(10);
            assert_eq!(recent.len(), 3);
            assert_eq!(recent[0].seq, 3);
            assert_eq!(recent[0].prev_hash, recent[1].hash);
            assert!(logger2.verify_integrity());
        }

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn detects_tampered_audit_chain() {
        let home = temp_audit_dir("tamper");
        {
            let logger = AuditLogger::with_dir(home.clone());
            logger.log(
                AuditEventKind::PromptDispatch,
                "agy",
                "/proj",
                RiskLevel::Low,
                ExecutionPolicy::Guarded,
                "Run tests",
            );
            logger.flush();
        }

        let file = sorted_audit_files(&home.join("audit")).pop().unwrap();
        let orig = fs::read_to_string(&file).unwrap();
        let tampered = orig.replace("Run tests", "rm -rf /");
        fs::write(&file, tampered).unwrap();

        let logger_check = AuditLogger::with_dir(home.clone());
        assert!(!logger_check.verify_integrity());

        drop(logger_check);
        let _ = fs::remove_dir_all(&home);
    }
}
