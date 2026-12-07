use egui::Color32;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::theme::palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    #[default]
    AqroReserve,
    AppleGraphite,
    BridgeMidnight,
    AqroDaylight,
    HighContrastDark,
}

impl ThemePreset {
    #[allow(dead_code)]
    pub const ALL: [ThemePreset; 5] = [
        ThemePreset::AqroReserve,
        ThemePreset::AppleGraphite,
        ThemePreset::BridgeMidnight,
        ThemePreset::AqroDaylight,
        ThemePreset::HighContrastDark,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ThemePreset::AqroReserve => "Aqro Reserve (Gold)",
            ThemePreset::AppleGraphite => "Apple Pro Graphite",
            ThemePreset::BridgeMidnight => "Bridge Midnight",
            ThemePreset::AqroDaylight => "Aqro Daylight",
            ThemePreset::HighContrastDark => "High Contrast Dark",
        }
    }

    pub fn next(&self) -> ThemePreset {
        match self {
            ThemePreset::AqroReserve => ThemePreset::AppleGraphite,
            ThemePreset::AppleGraphite => ThemePreset::BridgeMidnight,
            ThemePreset::BridgeMidnight => ThemePreset::AqroDaylight,
            ThemePreset::AqroDaylight => ThemePreset::HighContrastDark,
            ThemePreset::HighContrastDark => ThemePreset::AqroReserve,
        }
    }
}

/// BridgeMind-inspired Operational Workspace Modes
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WorkspaceMode {
    #[default]
    Code,
    Board,
    Thread,
}

impl WorkspaceMode {
    pub fn label(&self) -> &'static str {
        match self {
            WorkspaceMode::Code => "Code",
            WorkspaceMode::Board => "Board",
            WorkspaceMode::Thread => "Thread",
        }
    }
}

/// Herdr-inspired Real-Time Agent Telemetry States
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentActivityState {
    Working,
    NeedsYou,
    Done,
    Idle,
    Exited(u32),
}

impl AgentActivityState {
    pub fn label(&self) -> &'static str {
        match self {
            AgentActivityState::Working => "Working",
            AgentActivityState::NeedsYou => "Needs You",
            AgentActivityState::Done => "Done",
            AgentActivityState::Idle => "Idle",
            AgentActivityState::Exited(_) => "Exited",
        }
    }

    pub fn color(&self) -> Color32 {
        let p = palette();
        match self {
            AgentActivityState::Working => p.status_working,
            AgentActivityState::NeedsYou => p.status_needs_you,
            AgentActivityState::Done => p.status_done,
            AgentActivityState::Idle => p.fg_dim,
            AgentActivityState::Exited(_) => p.status_error,
        }
    }
}

/// 1-Click Multi-Agent Squad Presets
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SquadPreset {
    PairAgyClaude,
    TriadFullStack,
    QuadSwarm,
}

impl SquadPreset {
    pub fn title(&self) -> &'static str {
        match self {
            SquadPreset::PairAgyClaude => "Pair Squad (AGY + Claude)",
            SquadPreset::TriadFullStack => "Full-Stack Triad (3 Agents)",
            SquadPreset::QuadSwarm => "4× Parallel Swarm Grid",
        }
    }

    pub fn subtitle(&self) -> &'static str {
        match self {
            SquadPreset::PairAgyClaude => "50/50 split: Antigravity + Claude Code",
            SquadPreset::TriadFullStack => "Architect (AGY) + Builder (Claude) + QA (OpenCode)",
            SquadPreset::QuadSwarm => "2×2 balanced grid for high-throughput tasks",
        }
    }
}

/// BridgeMind Kanban Mission Control Models
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KanbanStatus {
    Backlog,
    InProgress,
    Review,
    Done,
}

impl KanbanStatus {
    pub const ALL: [KanbanStatus; 4] = [
        KanbanStatus::Backlog,
        KanbanStatus::InProgress,
        KanbanStatus::Review,
        KanbanStatus::Done,
    ];

    pub fn title(&self) -> &'static str {
        match self {
            KanbanStatus::Backlog => "BACKLOG",
            KanbanStatus::InProgress => "IN PROGRESS",
            KanbanStatus::Review => "NEEDS REVIEW",
            KanbanStatus::Done => "SHIPPED",
        }
    }

    pub fn prev(&self) -> Option<KanbanStatus> {
        match self {
            KanbanStatus::Backlog => None,
            KanbanStatus::InProgress => Some(KanbanStatus::Backlog),
            KanbanStatus::Review => Some(KanbanStatus::InProgress),
            KanbanStatus::Done => Some(KanbanStatus::Review),
        }
    }

    pub fn next(&self) -> Option<KanbanStatus> {
        match self {
            KanbanStatus::Backlog => Some(KanbanStatus::InProgress),
            KanbanStatus::InProgress => Some(KanbanStatus::Review),
            KanbanStatus::Review => Some(KanbanStatus::Done),
            KanbanStatus::Done => None,
        }
    }
}

pub(crate) fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ExecutionPolicy {
    #[default]
    Guarded,
    WorkspaceSafe,
    Unrestricted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub enum TaskPriority {
    Urgent,
    High,
    #[default]
    Normal,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceItem {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTask {
    pub id: String,
    pub title: String,
    pub brief: String,
    pub status: KanbanStatus,
    pub agent: AgentType,
    #[serde(default)]
    pub isolate_worktree: bool,
    #[serde(default)]
    pub linked_pane_id: Option<String>,
    #[serde(default)]
    pub linked_ws_id: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub priority: TaskPriority,
    #[serde(default)]
    pub sort_order: f64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub checklist: Vec<AcceptanceItem>,
    #[serde(default)]
    pub worktree_branch: Option<String>,
    #[serde(default)]
    pub base_branch: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentType {
    Agy,
    Claude,
    OpenCode,
    Hermes,
    Codex,
    Gemini,
    Aider,
    Custom,
}

impl AgentType {
    pub const ALL_AGENTS: [AgentType; 7] = [
        AgentType::Agy,
        AgentType::Claude,
        AgentType::OpenCode,
        AgentType::Hermes,
        AgentType::Codex,
        AgentType::Gemini,
        AgentType::Aider,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            AgentType::Agy => "agy",
            AgentType::Claude => "claude",
            AgentType::OpenCode => "opencode",
            AgentType::Hermes => "hermes",
            AgentType::Codex => "codex",
            AgentType::Gemini => "gemini",
            AgentType::Aider => "aider",
            AgentType::Custom => "custom",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            AgentType::Agy => "Antigravity",
            AgentType::Claude => "Claude Code",
            AgentType::OpenCode => "OpenCode",
            AgentType::Hermes => "Hermes",
            AgentType::Codex => "Codex CLI",
            AgentType::Gemini => "Gemini CLI",
            AgentType::Aider => "Aider",
            AgentType::Custom => "System Shell",
        }
    }

    pub fn short_badge(&self) -> &'static str {
        match self {
            AgentType::Agy => "AGY",
            AgentType::Claude => "CLAUDE",
            AgentType::OpenCode => "OPEN",
            AgentType::Hermes => "HERMES",
            AgentType::Codex => "CODEX",
            AgentType::Gemini => "GEMINI",
            AgentType::Aider => "AIDER",
            AgentType::Custom => "SHELL",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            AgentType::Agy => "Google DeepMind Pair-Programming CLI",
            AgentType::Claude => "Anthropic Autonomous Coding CLI",
            AgentType::OpenCode => "Open-Source Terminal Coding Agent",
            AgentType::Hermes => "Autonomous Multi-Step Agent CLI",
            AgentType::Codex => "OpenAI Terminal Coding CLI",
            AgentType::Gemini => "Google Gemini Terminal Coding Agent",
            AgentType::Aider => "Git-Native AI Pair Programmer CLI",
            AgentType::Custom => "Native PowerShell / Bash Session",
        }
    }

    pub fn accent_color(&self) -> Color32 {
        let p = palette();
        match self {
            AgentType::Agy => p.accent_primary,
            AgentType::Claude => p.status_needs_you,
            AgentType::OpenCode => p.accent_secondary,
            AgentType::Hermes => p.status_working,
            AgentType::Codex => p.status_done,
            AgentType::Gemini => p.accent_bright,
            AgentType::Aider => p.ansi_bright[5],
            AgentType::Custom => p.fg_muted,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: AgentType,
    pub name: String,
    pub command: String,
    pub binary_path: Option<String>,
    pub detected: bool,
    pub version: Option<String>,
    pub description: String,
    pub supports_profiles: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub agent: AgentType,
    pub alias: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub storage_path: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub default_args: Vec<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub secret_keys: Vec<String>,
    #[serde(default = "default_true")]
    pub isolate_credentials: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillSource {
    Claude,
    Agy,
    Opensource,
}

impl SkillSource {
    pub fn label(&self) -> &'static str {
        match self {
            SkillSource::Claude => "Anthropic / Claude",
            SkillSource::Agy => "Google Antigravity",
            SkillSource::Opensource => "Open Source",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceSkill {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub source: SkillSource,
    pub author: String,
    pub version: String,
    pub downloads: u32,
    pub stars: u32,
    pub trigger_conditions: Vec<String>,
    pub tags: Vec<String>,
    pub content: String,
    #[serde(default)]
    pub is_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub name: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub trigger_conditions: Vec<String>,
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub source: Option<SkillSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub active_skills: Vec<String>,
    pub default_agent: AgentType,
    #[serde(default)]
    pub default_profile_id: Option<String>,
    pub last_opened: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPrompt {
    pub id: String,
    pub title: String,
    pub category: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub auto_submit: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatus {
    pub path: String,
    pub status: String,
    pub status_text: String,
    pub staged: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    pub staged: Vec<GitFileStatus>,
    pub unstaged: Vec<GitFileStatus>,
    pub untracked: Vec<GitFileStatus>,
    pub clean: bool,
    pub repo_root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub date: String,
    pub message: String,
    pub refs: String,
}

// ── Tiling & Workspace Layout Models ──

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LayoutNode {
    Pane {
        id: String,
        pane_id: String,
    },
    Split {
        id: String,
        direction: SplitDirection,
        ratio: f32,
        first: Box<LayoutNode>,
        second: Box<LayoutNode>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PaneRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapPosition {
    Left,
    Right,
    Top,
    Bottom,
    Swap,
    WorkspaceLeft,
    WorkspaceRight,
    WorkspaceTop,
    WorkspaceBottom,
}

impl SnapPosition {
    pub fn is_workspace(&self) -> bool {
        matches!(
            self,
            SnapPosition::WorkspaceLeft
                | SnapPosition::WorkspaceRight
                | SnapPosition::WorkspaceTop
                | SnapPosition::WorkspaceBottom
        )
    }

    pub fn label(&self) -> &'static str {
        match self {
            SnapPosition::Left => "Snap Left 50%",
            SnapPosition::Right => "Snap Right 50%",
            SnapPosition::Top => "Snap Top 50%",
            SnapPosition::Bottom => "Snap Bottom 50%",
            SnapPosition::Swap => "Swap Panes",
            SnapPosition::WorkspaceLeft => "Workspace Left Half",
            SnapPosition::WorkspaceRight => "Workspace Right Half",
            SnapPosition::WorkspaceTop => "Workspace Top Half",
            SnapPosition::WorkspaceBottom => "Workspace Bottom Half",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SnapTarget {
    pub target_pane_id: Option<String>,
    pub position: SnapPosition,
    pub rect: egui::Rect,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PaneLifecycle {
    #[default]
    Live,
    Dormant {
        last_exit: Option<u32>,
        snapshot_lines: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeSessionRef {
    pub id: String,
    pub exact: bool,
    #[serde(default)]
    pub profile_id: Option<String>,
    pub captured_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaneState {
    pub id: String,
    #[serde(skip)]
    pub session_id: String,
    pub agent: AgentType,
    #[allow(dead_code)]
    pub title: String,
    pub profile_id: Option<String>,
    pub profile_alias: Option<String>,
    pub worktree_branch: Option<String>,
    pub cwd: String,
    pub args: Vec<String>,
    pub is_maximized: bool,
    pub is_floating: bool,
    pub floating_rect: PaneRect,
    pub z_index: u32,
    pub font_size: f32,
    #[serde(default)]
    pub lifecycle: PaneLifecycle,
    #[serde(default)]
    pub policy: ExecutionPolicy,
    #[serde(default)]
    pub base_branch: Option<String>,
    #[serde(default)]
    pub role_alias: Option<String>,
    #[serde(default)]
    pub custom_title: Option<String>,
    #[serde(default)]
    pub color_idx: Option<u8>,
    #[serde(default)]
    pub native: Option<NativeSessionRef>,
    #[serde(default)]
    pub last_active_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub layout: Option<LayoutNode>,
    pub panes: HashMap<String, PaneState>,
    pub active_pane_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionTelemetrySummary {
    pub wall_elapsed_secs: u64,
    pub active_working_secs: u64,
    pub turn_count: u32,
    pub estimated_cost_usd: Option<f64>,
    pub tokens_hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardinalDir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollisionPeer {
    pub branch: String,
    pub cwd: String,
    pub agent_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCollision {
    pub rel_path: String,
    pub has_conflict: bool,
    pub peers: Vec<CollisionPeer>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollisionReport {
    pub collisions_by_cwd: HashMap<String, Vec<FileCollision>>,
    pub shared_cwds: HashMap<String, usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateType {
    Empty,
    ReactVite,
    NodeTs,
    PythonFastApi,
    RustCargo,
}

impl TemplateType {
    pub const ALL: [TemplateType; 5] = [
        TemplateType::Empty,
        TemplateType::ReactVite,
        TemplateType::NodeTs,
        TemplateType::PythonFastApi,
        TemplateType::RustCargo,
    ];

    pub fn title(&self) -> &'static str {
        match self {
            TemplateType::Empty => "Empty Git Repository",
            TemplateType::ReactVite => "React 19 + Vite + TypeScript",
            TemplateType::NodeTs => "Node.js + TypeScript Service",
            TemplateType::PythonFastApi => "Python FastAPI Backend",
            TemplateType::RustCargo => "Pure Rust Cargo Binary",
        }
    }

    pub fn subtitle(&self) -> &'static str {
        match self {
            TemplateType::Empty => "Clean directory with .gitignore, README.md, and git init",
            TemplateType::ReactVite => "Modern frontend SPA starter with Vite 6 & TypeScript",
            TemplateType::NodeTs => "Fast backend/CLI starter with tsx & strict TypeScript",
            TemplateType::PythonFastApi => "Async REST API with FastAPI, Uvicorn & Pydantic",
            TemplateType::RustCargo => "Native Rust 2021 edition binary crate ready for cargo run",
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewProjectWizardState {
    pub step: u8,
    pub name: String,
    pub path: String,
    pub template: TemplateType,
    pub agent_windows: HashMap<AgentType, u8>,
    pub skills: Vec<String>,
    pub attached_prompt_ids: Vec<String>,
    pub error: Option<String>,
}

impl Default for NewProjectWizardState {
    fn default() -> Self {
        let mut agent_windows = HashMap::new();
        agent_windows.insert(AgentType::Agy, 1);
        agent_windows.insert(AgentType::Claude, 0);
        agent_windows.insert(AgentType::OpenCode, 0);
        agent_windows.insert(AgentType::Hermes, 0);
        agent_windows.insert(AgentType::Codex, 0);
        agent_windows.insert(AgentType::Gemini, 0);
        agent_windows.insert(AgentType::Aider, 0);

        let default_dir = dirs::desktop_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .to_string_lossy()
            .to_string();

        Self {
            step: 1,
            name: String::new(),
            path: default_dir,
            template: TemplateType::Empty,
            agent_windows,
            skills: Vec::new(),
            attached_prompt_ids: Vec::new(),
            error: None,
        }
    }
}
