use egui::{Context, CornerRadius, Key, Modifiers, Order, Pos2, RichText, Stroke};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::crew::identity::{
    pane_display_name, pane_display_with_handle, resolve_spawn_identity,
};
use crate::crew::native_session::{
    agent_supports_discovery, extract_explicit_native_id, is_valid_native_session_id,
    prepare_fresh_launch_args_and_native, resolve_wake_resume_args, DiscoverCtx,
    DiscoverEnvPaths, LiveNativeSessionRegistry, NativeDiscoveryWorker,
};
use crate::managers::agents::{resolve_binary_path, AgentDetector};
use crate::managers::audit::{AuditEventKind, AuditLogger};
use crate::managers::git::{provision_git_worktree_from, GitEvent, GitRequest, GitWorker};
use crate::managers::policy::evaluate_command_risk;
use crate::managers::profiles::ProfileManager;
use crate::managers::projects::{normalize_key, ProjectManager};
use crate::managers::prompts::{PromptContext, PromptVaultManager};
use crate::managers::pty::{PtyManager, TerminalSession};
use crate::managers::session_store::{SessionStore, MAX_SNAPSHOT_LINES};
use crate::managers::skills::SkillLibrary;
use crate::managers::tasks::{StartupResume, TaskBoardManager};
use crate::managers::{apply_no_window, aqro_home, system32_exe};
use crate::notify::{AttentionHub, NotifyConfig, WatchTarget};
use crate::theme::{apply_theme_visuals, install_fonts_once, paint_modal_scrim, palette};
use crate::tiling::WorkspaceManager;
use crate::types::{
    AgentActivityState, AgentTask, AgentType, CardinalDir, CollisionReport, ExecutionPolicy,
    GitCommit, GitStatus, KanbanStatus, NewProjectWizardState, PaneLifecycle, PaneState, Project,
    RiskLevel, SplitDirection, SquadPreset, ThemePreset, WorkspaceMode,
};
use crate::ui::board_view::{render_board_view, BoardAction, BoardUiState};
use crate::ui::diff_viewer::DiffStudioAction;
use crate::ui::drawers::{
    render_diff_modal, render_git_drawer, render_scratchpad_drawer, render_template_preview_modal,
    DiffModalState, GitDrawerAction, GitUiState, ScratchpadAction, ScratchpadUiState,
    TemplatePreviewState,
};
use crate::ui::header::{
    handle_frameless_resize_edges, render_header, render_workspace_bar, FleetSummary,
    HeaderAction, WorkspaceBarAction,
};
use crate::ui::link_detector::{open_safe_external_url, resolve_link_file};
use crate::ui::modals::{
    render_audit_log_modal, render_broadcast_modal, render_handoff_modal, render_launcher_modal,
    render_omni_spotlight, render_profiles_modal, render_project_wizard, render_quit_confirm_modal,
    render_shortcuts_modal, render_skill_library_modal, AuditLogModalState, BroadcastState,
    HandoffAction, HandoffModalState, LauncherState, PaletteCommand, PaletteState,
    ProfilesModalState, SkillModalState, SpotlightAction, SpotlightContext,
};
use crate::ui::rename_popup::{render_rename_popup, RenameAction, RenamePopupState};
use crate::ui::resume_dialog::{
    render_resume_dialog, ResumeDialogAction, ResumeDialogState,
};
use crate::ui::settings_modal::{render_settings_modal, SettingsAction, SettingsModalState};
use crate::ui::sidebar::{collect_fleet_entries, render_project_sidebar, SidebarAction};
use crate::ui::terminal_view::{terminal_canvas_id, PaneUiState};
use crate::ui::thread_view::{render_thread_view, ThreadAction, ThreadUiState};
use crate::ui::tiling_grid::{render_tiling_grid, DragSnapState, GridAction, WakeStrategy};

#[derive(Clone, Debug)]
enum ProfileSelection {
    AutoDefault,
    Explicit(Option<String>),
}

pub struct PendingBrief {
    pub session_id: String,
    pub pane_id: String,
    pub brief: String,
    pub min_ready_at: Instant,
    pub deadline_at: Instant,
}

struct WorktreeJobResult {
    ws_id: String,
    custom_name: Option<String>,
    agent: AgentType,
    profile_sel: ProfileSelection,
    base_cwd: String,
    args: Vec<String>,
    split_dir: SplitDirection,
    policy: ExecutionPolicy,
    base_branch: Option<String>,
    kanban_task: Option<AgentTask>,
    pending_brief_text: Option<String>,
    outcome: Result<(String, String), String>,
}

struct PendingWorktreeJob {
    task_id: Option<String>,
    rx: Receiver<WorktreeJobResult>,
}

#[derive(Clone, Debug)]
pub struct ShippedWorktreeCleanup {
    pub task_id: String,
    pub repo_cwd: String,
    pub wt_path: String,
    pub branch: String,
    pub dirty_count: usize,
    pub unmerged_commits: usize,
}

pub struct AqroApp {
    // Native Subsystems
    pub agent_detector: AgentDetector,
    pub profile_mgr: ProfileManager,
    pub project_mgr: ProjectManager,
    pub vault_mgr: PromptVaultManager,
    pub skill_lib: SkillLibrary,
    pub task_mgr: TaskBoardManager,
    pub pty_mgr: PtyManager,
    pub git_worker: GitWorker,
    pub discovery_worker: NativeDiscoveryWorker,
    discovery_pending_panes: HashMap<String, String>,
    pub native_registry: LiveNativeSessionRegistry,
    pub wake_queue: VecDeque<(String, WakeStrategy)>,
    next_wake_at: Option<Instant>,
    pub ws_mgr: WorkspaceManager,
    pub session_store: SessionStore,
    pub audit_logger: AuditLogger,

    // Studio Mode & Theme State
    pub mode: WorkspaceMode,
    pub theme: ThemePreset,
    pub sidebar_collapsed: bool,
    pub sidebar_filter: String,
    pub fallback_cwd: String,
    pub renaming_ws: Option<(String, String)>,
    pub pane_ui: HashMap<String, PaneUiState>,
    pub drag_state: DragSnapState,
    pub board_ui: BoardUiState,
    pub thread_ui: ThreadUiState,
    pub pending_briefs: Vec<PendingBrief>,
    worktree_jobs: Vec<PendingWorktreeJob>,
    last_focus_sync: (String, Option<String>, WorkspaceMode),
    pub collision_report: CollisionReport,
    pub pending_shipped_safety_task_id: Option<String>,
    pub shipped_cleanup_confirm: Option<ShippedWorktreeCleanup>,
    pub last_collision_poll: Instant,
    pub last_session_save: Instant,
    pub session_dirty: bool,
    pub landmark_focus_idx: usize,
    landmark_cycled_this_frame: bool,

    // Drawers & Modals
    pub is_git_open: bool,
    pub git_status: GitStatus,
    pub git_commits: Vec<GitCommit>,
    pub git_branches: Vec<String>,
    pub git_ui: GitUiState,
    pub last_git_cwd: String,
    pub last_git_poll: Instant,

    pub is_scratchpad_open: bool,
    pub scratchpad_ui: ScratchpadUiState,

    pub launcher: LauncherState,
    pub wizard_open: bool,
    pub wizard_state: NewProjectWizardState,
    pub skill_modal: SkillModalState,
    pub profiles_modal: ProfilesModalState,
    pub broadcast_modal: BroadcastState,
    pub palette_ui: PaletteState,
    pub audit_modal: AuditLogModalState,
    pub handoff_modal: HandoffModalState,
    pub rename_popup: RenamePopupState,
    pub resume_dialog: ResumeDialogState,
    pub settings_modal: SettingsModalState,
    pub template_preview: Option<TemplatePreviewState>,
    pub shortcuts_open: bool,
    pub quit_confirm_open: bool,
    pub allow_immediate_quit: bool,

    pub toast: Option<(String, bool, Instant)>,

    /// Desktop attention notifications (toasts, chimes, floating bubble).
    pub attention: AttentionHub,
}

fn notify_config(s: &crate::managers::tasks::AppSettings) -> NotifyConfig {
    NotifyConfig {
        desktop: s.notify_desktop,
        sound: s.notify_sound,
        bubble: s.notify_bubble,
        on_done: s.notify_on_done,
        reduced_motion: s.reduced_motion,
    }
}

impl AqroApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let app = Self::new_with_ctx(cc.egui_ctx.clone());
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = handle.as_raw() {
                    app.attention.set_root_hwnd(w.hwnd.get());
                }
            }
        }
        app
    }

    pub fn new_with_ctx(egui_ctx: Context) -> Self {
        Self::init_with_home(egui_ctx, aqro_home(), true)
    }

    #[allow(dead_code)]
    pub fn new_with_ctx_and_home(egui_ctx: Context, home_dir: PathBuf) -> Self {
        Self::init_with_home(egui_ctx, home_dir, false)
    }

    fn init_with_home(egui_ctx: Context, home_dir: PathBuf, use_keyring: bool) -> Self {
        install_fonts_once(&egui_ctx);

        let mut task_mgr = TaskBoardManager::with_dir(home_dir.clone());
        let session_store = SessionStore::with_dir(home_dir.clone());
        let audit_logger = AuditLogger::with_dir(home_dir.clone());

        let (ws_mgr, initial_mode) = if task_mgr.settings.restore_sessions {
            if let Some(persisted) = session_store.load_state() {
                let mode = persisted.mode;
                let mut mgr = WorkspaceManager::from_persisted(persisted);
                let mut restored_pane_ids = HashSet::new();
                for ws in &mut mgr.workspaces {
                    for (pane_id, pane) in ws.panes.iter_mut() {
                        restored_pane_ids.insert(pane_id.clone());
                        if let PaneLifecycle::Dormant { snapshot_lines, .. } = &mut pane.lifecycle {
                            *snapshot_lines = session_store.load_pane_snapshot(pane_id);
                        }
                    }
                }
                let mut links_changed = false;
                for t in &mut task_mgr.tasks {
                    if let Some(ref pid) = t.linked_pane_id {
                        if !restored_pane_ids.contains(pid) {
                            t.linked_pane_id = None;
                            t.linked_ws_id = None;
                            links_changed = true;
                        }
                    }
                }
                if links_changed {
                    task_mgr.save_tasks();
                }
                (mgr, mode)
            } else {
                task_mgr.clear_all_runtime_links();
                (WorkspaceManager::new(), WorkspaceMode::Code)
            }
        } else {
            task_mgr.clear_all_runtime_links();
            (WorkspaceManager::new(), WorkspaceMode::Code)
        };

        let initial_theme = task_mgr.settings.theme;
        let initial_collapsed = task_mgr.settings.sidebar_collapsed;
        let default_policy = task_mgr.settings.default_policy;
        apply_theme_visuals(&egui_ctx, initial_theme);

        let project_mgr = ProjectManager::with_dir(home_dir.clone());
        let initial_cwd = project_mgr
            .list()
            .into_iter()
            .find(|p| Path::new(&p.path).is_dir())
            .map(|p| p.path)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .to_string_lossy()
                    .to_string()
            });

        let profile_mgr = ProfileManager::with_dir_and_keyring(home_dir.clone(), use_keyring);
        let vault_mgr = PromptVaultManager::with_dir(home_dir.clone());
        let skill_lib = SkillLibrary::with_dir(home_dir.join("skills"));
        let initial_scratchpad = vault_mgr.load_scratchpad();
        let git_worker = GitWorker::new(egui_ctx.clone());
        let discovery_worker = NativeDiscoveryWorker::new(egui_ctx.clone());
        git_worker.send(GitRequest::Refresh {
            cwd: initial_cwd.clone(),
        });

        let last_focus_sync = (
            ws_mgr.active_workspace_id.clone(),
            ws_mgr.active().active_pane_id.clone(),
            initial_mode,
        );
        let mut git_ui = GitUiState::new();
        git_ui.scoped_cwd = initial_cwd.clone();
        let launcher = LauncherState {
            policy: default_policy,
            ..Default::default()
        };
        let mut resume_dialog = ResumeDialogState::from_workspaces(&ws_mgr.workspaces);
        let mut wake_queue = VecDeque::new();
        if !resume_dialog.rows.is_empty() {
            match task_mgr.settings.startup_resume {
                StartupResume::Ask => {
                    resume_dialog.open = true;
                }
                StartupResume::Auto => {
                    for row in &resume_dialog.rows {
                        wake_queue.push_back((row.pane_id.clone(), WakeStrategy::Resume));
                    }
                }
                StartupResume::Never => {}
            }
        }

        let now = Instant::now();
        // Watcher thread only in the real app; unit tests construct many apps and must stay silent.
        let attention = AttentionHub::new(
            &egui_ctx,
            notify_config(&task_mgr.settings),
            task_mgr.settings.bubble_center,
            !cfg!(test),
        );

        Self {
            agent_detector: AgentDetector::new(),
            profile_mgr,
            project_mgr,
            vault_mgr,
            skill_lib,
            task_mgr,
            pty_mgr: PtyManager::new(egui_ctx),
            git_worker,
            discovery_worker,
            discovery_pending_panes: HashMap::new(),
            native_registry: LiveNativeSessionRegistry::default(),
            wake_queue,
            next_wake_at: None,
            ws_mgr,
            session_store,
            audit_logger,
            mode: initial_mode,
            theme: initial_theme,
            sidebar_collapsed: initial_collapsed,
            sidebar_filter: String::new(),
            fallback_cwd: initial_cwd.clone(),
            renaming_ws: None,
            pane_ui: HashMap::new(),
            drag_state: DragSnapState::default(),
            board_ui: BoardUiState::default(),
            thread_ui: ThreadUiState::new(),
            pending_briefs: Vec::new(),
            worktree_jobs: Vec::new(),
            last_focus_sync,
            collision_report: CollisionReport::default(),
            pending_shipped_safety_task_id: None,
            shipped_cleanup_confirm: None,
            last_collision_poll: now,
            last_session_save: now,
            session_dirty: false,
            landmark_focus_idx: 2,
            landmark_cycled_this_frame: false,
            is_git_open: false,
            git_status: GitStatus::default(),
            git_commits: Vec::new(),
            git_branches: Vec::new(),
            git_ui,
            last_git_cwd: initial_cwd,
            last_git_poll: now,
            is_scratchpad_open: false,
            scratchpad_ui: ScratchpadUiState::new(initial_scratchpad),
            launcher,
            wizard_open: false,
            wizard_state: NewProjectWizardState::default(),
            skill_modal: SkillModalState::default(),
            profiles_modal: ProfilesModalState::default(),
            broadcast_modal: BroadcastState::default(),
            palette_ui: PaletteState::default(),
            audit_modal: AuditLogModalState::default(),
            handoff_modal: HandoffModalState::default(),
            rename_popup: RenamePopupState::default(),
            resume_dialog,
            settings_modal: SettingsModalState::default(),
            template_preview: None,
            shortcuts_open: false,
            quit_confirm_open: false,
            allow_immediate_quit: false,
            toast: None,
            attention,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn uses_os_keyring(&self) -> bool {
        self.profile_mgr.uses_os_keyring()
    }

    fn active_cwd(&self) -> String {
        self.ws_mgr
            .active_pane()
            .map(|p| p.cwd.clone())
            .unwrap_or_else(|| self.fallback_cwd.clone())
    }

    fn is_terminal_visible(&self) -> bool {
        self.mode != WorkspaceMode::Board && !self.any_window_modal_open()
    }

    fn any_window_modal_open(&self) -> bool {
        self.launcher.open
            || self.wizard_open
            || self.skill_modal.open
            || self.profiles_modal.open
            || self.broadcast_modal.open
            || self.palette_ui.open
            || self.audit_modal.open
            || self.handoff_modal.open
            || self.rename_popup.open
            || self.resume_dialog.open
            || self.settings_modal.open
            || self.template_preview.as_ref().is_some_and(|t| t.open)
            || self.shortcuts_open
            || self.quit_confirm_open
            || self.git_ui.diff_modal.is_some()
            || self.shipped_cleanup_confirm.is_some()
    }

    fn any_modal_open(&self) -> bool {
        self.any_window_modal_open() || self.renaming_ws.is_some()
    }

    fn close_non_quit_modals(&mut self) {
        self.launcher.open = false;
        self.wizard_open = false;
        self.skill_modal.open = false;
        self.skill_modal.confirm_delete_skill = None;
        self.profiles_modal.open = false;
        self.profiles_modal.confirm_delete_id = None;
        self.broadcast_modal.open = false;
        self.palette_ui.open = false;
        self.audit_modal.open = false;
        self.handoff_modal.open = false;
        self.rename_popup.close();
        self.resume_dialog.close();
        self.settings_modal.open = false;
        self.template_preview = None;
        self.shortcuts_open = false;
        self.git_ui.diff_modal = None;
        self.git_ui.diff_confirm_discard = false;
        self.shipped_cleanup_confirm = None;
        self.pending_shipped_safety_task_id = None;
        self.renaming_ws = None;
    }

    fn is_any_terminal_canvas_id(&self, id: egui::Id) -> bool {
        self.ws_mgr
            .workspaces
            .iter()
            .any(|ws| ws.panes.keys().any(|pid| terminal_canvas_id(pid) == id))
    }

    /// True if any non-terminal input widget (e.g., Sidebar filter, Git commit box, Scratchpad, Search) holds focus
    fn non_terminal_widget_focused(&self, ctx: &Context) -> bool {
        if !ctx.wants_keyboard_input() {
            return false;
        }
        match ctx.memory(|m| m.focused()) {
            None => false,
            Some(fid) => !self.is_any_terminal_canvas_id(fid),
        }
    }

    fn sync_terminal_focus(&mut self, ctx: &Context, force: bool) {
        let cur_ws_id = self.ws_mgr.active_workspace_id.clone();
        let cur_pane_id = self.ws_mgr.active().active_pane_id.clone();
        let cur_state = (cur_ws_id, cur_pane_id.clone(), self.mode);

        if self.any_modal_open() {
            return;
        }

        let changed = cur_state != self.last_focus_sync;
        self.last_focus_sync = cur_state;

        if !changed && !force {
            return;
        }
        if self.mode != WorkspaceMode::Code {
            return;
        }
        if !force && self.non_terminal_widget_focused(ctx) {
            return;
        }

        if let Some(pid) = cur_pane_id {
            let search_focused = self
                .pane_ui
                .get(&pid)
                .is_some_and(|st| st.search_open && st.search_was_focused);
            if force || !search_focused {
                ctx.memory_mut(|m| m.request_focus(terminal_canvas_id(&pid)));
            }
        } else {
            ctx.memory_mut(|m| {
                if let Some(fid) = m.focused() {
                    if self.is_any_terminal_canvas_id(fid) {
                        m.surrender_focus(fid);
                    }
                }
            });
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some((msg.into(), is_error, Instant::now()));
    }

    pub fn cycle_theme(&mut self, ctx: &Context) {
        self.theme = self.theme.next();
        self.task_mgr.settings.theme = self.theme;
        self.task_mgr.save_settings();
        apply_theme_visuals(ctx, self.theme);
        self.show_toast(format!("Theme: {}", self.theme.label()), false);
    }

    fn toggle_sidebar(&mut self) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        self.task_mgr.settings.sidebar_collapsed = self.sidebar_collapsed;
        self.task_mgr.save_settings();
    }

    fn append_brief_to_scratchpad(&mut self, brief: &str, is_fallback: bool) {
        if !self.scratchpad_ui.scratchpad_text.is_empty() {
            self.scratchpad_ui.scratchpad_text.push_str("\n\n---\n\n");
        }
        self.scratchpad_ui.scratchpad_text.push_str(brief);
        self.scratchpad_ui.tab_vault = false;
        self.scratchpad_ui.dirty = false;
        self.scratchpad_ui.last_edit_at = None;
        let prefix = if is_fallback {
            "Fallback shell detected"
        } else {
            "System Shell detected"
        };
        match self
            .vault_mgr
            .try_save_scratchpad(&self.scratchpad_ui.scratchpad_text)
        {
            Ok(()) => {
                self.show_toast(
                    format!(
                        "{prefix} — brief saved to Scratchpad instead of executing as shell commands"
                    ),
                    true,
                );
            }
            Err(e) => {
                self.show_toast(
                    format!("{prefix} — failed saving brief to Scratchpad: {e}"),
                    true,
                );
            }
        }
    }

    fn persist_session_state(&mut self, with_snapshots: bool) {
        if !self.task_mgr.settings.restore_sessions {
            return;
        }
        // Sample `last_active_at` from PTY output timestamps only on save, never per frame.
        for ws in &mut self.ws_mgr.workspaces {
            for pane in ws.panes.values_mut() {
                if matches!(pane.lifecycle, PaneLifecycle::Live) {
                    if let Some(sess) = self.pty_mgr.get(&pane.session_id) {
                        if let Some(ts) = sess.last_output_epoch_secs() {
                            pane.last_active_at =
                                Some(pane.last_active_at.map_or(ts, |prev| prev.max(ts)));
                        }
                        if with_snapshots {
                            let lines = sess.extract_scrollback_tail(MAX_SNAPSHOT_LINES);
                            self.session_store.save_pane_snapshot(&pane.id, &lines);
                        }
                    }
                }
            }
        }
        let persisted = self
            .ws_mgr
            .to_persisted(self.mode, chrono::Utc::now().timestamp_millis());
        let _ = self.session_store.save_state(&persisted);
        self.session_dirty = false;
        self.last_session_save = Instant::now();
    }

    fn toggle_git_drawer(&mut self) {
        self.is_git_open = !self.is_git_open;
        if self.is_git_open {
            let cwd = self.active_cwd();
            self.git_worker.send(GitRequest::Refresh { cwd: cwd.clone() });
            self.git_worker.send(GitRequest::RefreshWorktrees { cwd });
        }
    }

    fn open_command_palette(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        if self.palette_ui.open {
            self.palette_ui.open = false;
        } else {
            self.close_non_quit_modals();
            self.palette_ui.open = true;
            self.palette_ui.query.clear();
            self.palette_ui.request_focus = true;
        }
    }

    fn toggle_settings_modal(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        if self.settings_modal.open {
            self.settings_modal.open = false;
        } else {
            self.close_non_quit_modals();
            self.settings_modal.open = true;
        }
    }

    fn toggle_skills_modal(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        if self.skill_modal.open {
            self.skill_modal.open = false;
            self.skill_modal.confirm_delete_skill = None;
        } else {
            self.close_non_quit_modals();
            self.skill_modal.open = true;
        }
    }

    fn toggle_profiles_modal(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        if self.profiles_modal.open {
            self.profiles_modal.open = false;
            self.profiles_modal.confirm_delete_id = None;
        } else {
            self.close_non_quit_modals();
            self.profiles_modal.open = true;
        }
    }

    fn toggle_audit_modal(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        if self.audit_modal.open {
            self.audit_modal.open = false;
        } else {
            self.close_non_quit_modals();
            self.audit_modal.needs_refresh = true;
            self.audit_modal.open = true;
        }
    }

    fn toggle_shortcuts_modal(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        if self.shortcuts_open {
            self.shortcuts_open = false;
        } else {
            self.close_non_quit_modals();
            self.shortcuts_open = true;
        }
    }

    fn open_broadcast_modal(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        self.close_non_quit_modals();
        self.broadcast_modal.selected_pane_ids = self
            .ws_mgr
            .active()
            .panes
            .values()
            .filter(|pn| {
                self.pty_mgr
                    .get(&pn.session_id)
                    .is_some_and(|s| s.is_exited().is_none())
            })
            .map(|pn| pn.id.clone())
            .collect();
        self.broadcast_modal.open = true;
    }

    fn find_pane_across_workspaces(&self, pane_id: &str) -> Option<PaneState> {
        self.ws_mgr
            .workspaces
            .iter()
            .find_map(|ws| ws.panes.get(pane_id).cloned())
    }

    fn find_pane_by_session(&self, session_id: &str) -> Option<PaneState> {
        self.ws_mgr.workspaces.iter().find_map(|ws| {
            ws.panes
                .values()
                .find(|p| !p.session_id.is_empty() && p.session_id == session_id)
                .cloned()
        })
    }

    fn summarize_text_for_audit(text: &str) -> String {
        let single: String = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(2)
            .collect::<Vec<_>>()
            .join(" | ");
        if single.chars().count() > 140 {
            let prefix: String = single.chars().take(139).collect();
            format!("{prefix}…")
        } else {
            single
        }
    }

    fn dispatch_text_to_session(
        &mut self,
        sess: &TerminalSession,
        pane_opt: Option<&PaneState>,
        text: &str,
        submit_enter: bool,
        allow_shell_commands: bool,
        kind: AuditEventKind,
    ) -> bool {
        if sess.is_exited().is_some() {
            self.show_toast("Target terminal session has exited", true);
            return false;
        }
        if !allow_shell_commands && (sess.agent == AgentType::Custom || sess.is_fallback_shell) {
            self.append_brief_to_scratchpad(text, sess.is_fallback_shell);
            return false;
        }
        let policy = pane_opt
            .map(|p| p.policy)
            .unwrap_or(self.task_mgr.settings.default_policy);
        let agent_name = pane_opt
            .map(|p| p.agent.display_name())
            .unwrap_or_else(|| sess.agent.display_name());
        let verdict = evaluate_command_risk(text, policy);
        let summary = Self::summarize_text_for_audit(text);
        if verdict.should_block(policy) {
            self.audit_logger.log(
                AuditEventKind::PolicyBlock,
                agent_name,
                &sess.cwd,
                verdict.level,
                policy,
                format!("Blocked ({:?}): {} — {}", verdict.level, verdict.reason, summary),
            );
            self.show_toast(
                format!("Blocked by policy ({:?}): {}", verdict.level, verdict.reason),
                true,
            );
            return false;
        }

        sess.paste_and_submit(text, submit_enter);
        self.audit_logger.log(
            kind,
            agent_name,
            &sess.cwd,
            verdict.level,
            policy,
            summary,
        );
        true
    }

    fn handle_quick_reply_bytes(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        confirm_override_log_only: bool,
    ) {
        let Some(sess) = self.pty_mgr.get(session_id) else {
            return;
        };
        if sess.is_exited().is_some() {
            return;
        }
        let pane_opt = self.find_pane_by_session(session_id);
        let policy = pane_opt
            .as_ref()
            .map(|p| p.policy)
            .unwrap_or(self.task_mgr.settings.default_policy);
        let agent_name = pane_opt
            .as_ref()
            .map(|p| p.agent.display_name())
            .unwrap_or_else(|| sess.agent.display_name());

        if bytes == b"n\r" {
            sess.write_bytes(bytes);
            self.audit_logger.log(
                AuditEventKind::QuickDeny,
                agent_name,
                &sess.cwd,
                RiskLevel::Low,
                policy,
                "Denied interactive agent prompt (n)",
            );
            return;
        }
        if bytes == b"\x03" {
            sess.write_bytes(bytes);
            return;
        }

        let is_approve = bytes == b"y\r" || bytes == b"\r";
        let snippet = sess.prompt_preview_snippet();
        let eval_src = if is_approve {
            snippet.as_str()
        } else {
            &String::from_utf8_lossy(bytes)
        };
        let verdict = evaluate_command_risk(eval_src, policy);
        if !confirm_override_log_only && verdict.should_block(policy) {
            self.audit_logger.log(
                AuditEventKind::PolicyBlock,
                agent_name,
                &sess.cwd,
                verdict.level,
                policy,
                format!(
                    "Blocked risky approval ({:?}): {} — {}",
                    verdict.level,
                    verdict.reason,
                    Self::summarize_text_for_audit(eval_src)
                ),
            );
            self.show_toast(
                format!(
                    "Blocked risky approval ({:?}): {}",
                    verdict.level, verdict.reason
                ),
                true,
            );
            return;
        }

        sess.write_bytes(bytes);
        if is_approve {
            self.audit_logger.log(
                AuditEventKind::QuickApprove,
                agent_name,
                &sess.cwd,
                verdict.level,
                policy,
                format!(
                    "Approved prompt ({})",
                    Self::summarize_text_for_audit(&snippet)
                ),
            );
        } else {
            self.audit_logger.log(
                AuditEventKind::PromptDispatch,
                agent_name,
                &sess.cwd,
                verdict.level,
                policy,
                Self::summarize_text_for_audit(&String::from_utf8_lossy(bytes)),
            );
        }
    }

    fn dispatch_git_request(&mut self, req: GitRequest) {
        let def_policy = self.task_mgr.settings.default_policy;
        match &req {
            GitRequest::Push { cwd } => {
                let v = evaluate_command_risk("git push", def_policy);
                self.audit_logger.log(
                    AuditEventKind::GitPush,
                    "git",
                    cwd,
                    v.level,
                    def_policy,
                    "git push",
                );
            }
            GitRequest::PushAndCreatePr {
                cwd,
                base_branch,
                title,
                ..
            } => {
                let v = evaluate_command_risk("git push", def_policy);
                self.audit_logger.log(
                    AuditEventKind::GitPush,
                    "gh",
                    cwd,
                    v.level,
                    def_policy,
                    format!("Push & create PR into {base_branch}: {title}"),
                );
            }
            GitRequest::MergeWorktree {
                cwd,
                branch,
                base_branch,
                squash,
                ..
            } => {
                let mode = if *squash { "squash-merge" } else { "merge" };
                self.audit_logger.log(
                    AuditEventKind::WorktreeOp,
                    "git",
                    cwd,
                    RiskLevel::Medium,
                    def_policy,
                    format!("Worktree {mode}: {branch} -> {base_branch}"),
                );
            }
            GitRequest::RemoveWorktree {
                cwd,
                worktree_path,
                delete_branch,
            } => {
                let risk = if delete_branch.is_some() {
                    RiskLevel::Medium
                } else {
                    RiskLevel::Low
                };
                self.audit_logger.log(
                    AuditEventKind::WorktreeOp,
                    "git",
                    cwd,
                    risk,
                    def_policy,
                    format!("Remove worktree {worktree_path}"),
                );
            }
            GitRequest::PruneWorktrees { cwd } => {
                self.audit_logger.log(
                    AuditEventKind::WorktreeOp,
                    "git",
                    cwd,
                    RiskLevel::Low,
                    def_policy,
                    "Prune stale git worktrees",
                );
            }
            _ => {}
        }
        self.git_worker.send(req);
    }

    fn open_rename_for_pane(&mut self, pane_id: &str) {
        if self.quit_confirm_open {
            return;
        }
        let Some(pane) = self.find_pane_across_workspaces(pane_id) else {
            self.show_toast("Pane not found for rename", true);
            return;
        };
        self.close_non_quit_modals();
        self.rename_popup.open_for_pane(&pane);
    }

    fn apply_pane_rename(&mut self, pane_id: &str, name: String, handle: String, color_idx: u8) {
        for ws in &mut self.ws_mgr.workspaces {
            if let Some(pane) = ws.panes.get_mut(pane_id) {
                pane.custom_title = Some(name);
                pane.role_alias = Some(handle);
                pane.color_idx = Some(color_idx);
                self.session_dirty = true;
                return;
            }
        }
    }

    fn open_handoff_for_pane(&mut self, pane_id: &str) {
        if self.quit_confirm_open {
            return;
        }
        let Some(pane) = self.find_pane_across_workspaces(pane_id) else {
            self.show_toast("Source pane not found for handoff", true);
            return;
        };
        let excerpt = match &pane.lifecycle {
            PaneLifecycle::Live => self
                .pty_mgr
                .get(&pane.session_id)
                .map(|s| s.extract_scrollback_tail(80).join("\n"))
                .unwrap_or_default(),
            PaneLifecycle::Dormant { snapshot_lines, .. } => {
                let start = snapshot_lines.len().saturating_sub(80);
                snapshot_lines[start..].join("\n")
            }
        };
        let git_diff_stat = if normalize_key(&pane.cwd) == normalize_key(&self.last_git_cwd)
            && self.git_status.repo_root.is_some()
        {
            let mut lines = vec![format!("Branch: {}", self.git_status.branch)];
            for f in &self.git_status.staged {
                lines.push(format!("  staged [{}]: {}", f.status, f.path));
            }
            for f in &self.git_status.unstaged {
                lines.push(format!("  unstaged [{}]: {}", f.status, f.path));
            }
            for f in &self.git_status.untracked {
                lines.push(format!("  untracked: {}", f.path));
            }
            if lines.len() == 1 {
                String::new()
            } else {
                lines.join("\n")
            }
        } else {
            String::new()
        };

        let source_label = pane_display_with_handle(&pane);

        self.close_non_quit_modals();
        self.handoff_modal = HandoffModalState {
            open: true,
            source_pane_id: pane.id,
            source_label,
            source_cwd: pane.cwd,
            target_mode: self.handoff_modal.target_mode,
            target_pane_id: None,
            spawn_agent: self.handoff_modal.spawn_agent,
            isolate_worktree: true,
            excerpt,
            git_diff_stat,
            include_diff_stat: true,
            note: String::new(),
            submit_enter: true,
        };
    }

    fn schedule_native_discovery(&mut self, session_id: String, ctx: DiscoverCtx) {
        if !agent_supports_discovery(ctx.agent) {
            return;
        }
        self.discovery_pending_panes
            .insert(ctx.pane_id.clone(), session_id.clone());
        self.discovery_worker.schedule(session_id, ctx);
    }

    fn cancel_native_discovery(&mut self, pane_id: &str) {
        if self.discovery_pending_panes.remove(pane_id).is_some() {
            self.discovery_worker.cancel(pane_id);
        }
    }

    fn poll_native_discovery(&mut self, ctx: &Context) {
        let mut drained = 0usize;
        while drained < 256 {
            let Some(res) = self.discovery_worker.try_recv() else {
                break;
            };
            drained += 1;
            if !is_valid_native_session_id(res.agent, &res.native.id) {
                continue;
            }
            let already_claimed = self.ws_mgr.workspaces.iter().any(|ws| {
                ws.panes.values().any(|p| {
                    p.id != res.pane_id
                        && p.agent == res.agent
                        && p.native.as_ref().is_some_and(|n| n.id == res.native.id)
                })
            });
            if already_claimed {
                continue;
            }
            self.prune_native_registry();
            if self
                .native_registry
                .owner_of(res.agent, &res.native.id)
                .is_some_and(|owner| owner != res.pane_id)
            {
                continue;
            }
            let mut applied = false;
            let mut claimed_id = None;
            for ws in &mut self.ws_mgr.workspaces {
                if let Some(p) = ws.panes.get_mut(&res.pane_id) {
                    if p.session_id == res.session_id
                        && p.agent == res.agent
                        && p.native.is_none()
                    {
                        claimed_id = Some(res.native.id.clone());
                        p.native = Some(res.native);
                        applied = true;
                    }
                    break;
                }
            }
            if applied {
                if let Some(nid) = claimed_id {
                    if self.is_pane_process_live(&res.pane_id) {
                        let _ = self
                            .native_registry
                            .try_acquire(res.agent, &nid, &res.pane_id);
                    }
                }
                self.discovery_pending_panes.remove(&res.pane_id);
                self.session_dirty = true;
            }
        }
        if drained >= 256 {
            ctx.request_repaint();
        }

        if self.discovery_pending_panes.is_empty() {
            return;
        }
        let pending: Vec<(String, String)> = self
            .discovery_pending_panes
            .iter()
            .map(|(p, s)| (p.clone(), s.clone()))
            .collect();
        for (pane_id, session_id) in pending {
            let Some(pane) = self.find_pane_across_workspaces(&pane_id) else {
                self.cancel_native_discovery(&pane_id);
                continue;
            };
            if pane.session_id != session_id || pane.native.is_some() {
                self.cancel_native_discovery(&pane_id);
                continue;
            }
            match self.pty_mgr.get(&session_id) {
                None => {
                    self.cancel_native_discovery(&pane_id);
                }
                Some(sess) if sess.is_exited().is_some() => {
                    self.discovery_pending_panes.remove(&pane_id);
                    self.discovery_worker.trigger_on_exit(&pane_id, &session_id);
                }
                Some(_) => {}
            }
        }
    }

    fn prune_native_registry(&mut self) {
        let ws_mgr = &self.ws_mgr;
        let pty_mgr = &self.pty_mgr;
        self.native_registry.prune_non_live(|pid| {
            ws_mgr.workspaces.iter().any(|ws| {
                ws.panes.get(pid).is_some_and(|p| {
                    matches!(p.lifecycle, PaneLifecycle::Live)
                        && pty_mgr
                            .get(&p.session_id)
                            .is_some_and(|s| s.is_exited().is_none())
                })
            })
        });
    }

    fn is_pane_process_live(&self, pane_id: &str) -> bool {
        let Some(pane) = self.find_pane_across_workspaces(pane_id) else {
            return false;
        };
        matches!(pane.lifecycle, PaneLifecycle::Live)
            && self
                .pty_mgr
                .get(&pane.session_id)
                .is_some_and(|s| s.is_exited().is_none())
    }

    fn pane_owner_label(&self, pane_id: &str) -> String {
        if let Some(pane) = self.find_pane_across_workspaces(pane_id) {
            if let Some(ref handle) = pane.role_alias {
                if !handle.trim().is_empty() {
                    return handle.clone();
                }
            }
            return pane_display_name(&pane).to_string();
        }
        pane_id.to_string()
    }

    /// S21: Checks whether `(agent, native_id)` is free (not live in any other pane).
    /// Returns `Err(owner_label)` if another live pane already holds it.
    fn check_native_session_available(
        &mut self,
        agent: AgentType,
        native_id: &str,
        requester_pane_id: &str,
    ) -> Result<(), String> {
        if !is_valid_native_session_id(agent, native_id) {
            return Ok(());
        }
        self.prune_native_registry();

        let req_key = if agent == AgentType::Claude {
            native_id.trim().to_ascii_lowercase()
        } else {
            native_id.trim().to_string()
        };

        // Also reconcile against any live workspace pane whose native ID matches (defensive backup).
        let live_conflict = self.ws_mgr.workspaces.iter().find_map(|ws| {
            ws.panes.values().find_map(|other| {
                if other.id == requester_pane_id
                    || other.agent != agent
                    || !matches!(other.lifecycle, PaneLifecycle::Live)
                {
                    return None;
                }
                let pty_alive = self
                    .pty_mgr
                    .get(&other.session_id)
                    .is_some_and(|s| s.is_exited().is_none());
                if !pty_alive {
                    return None;
                }
                let other_id = other
                    .native
                    .as_ref()
                    .map(|n| n.id.clone())
                    .or_else(|| extract_explicit_native_id(other.agent, &other.args))?;
                let other_key = if agent == AgentType::Claude {
                    other_id.trim().to_ascii_lowercase()
                } else {
                    other_id.trim().to_string()
                };
                if other_key == req_key {
                    Some(other.id.clone())
                } else {
                    None
                }
            })
        });
        if let Some(owner_id) = live_conflict {
            let _ = self.native_registry.try_acquire(agent, native_id, &owner_id);
            return Err(self.pane_owner_label(&owner_id));
        }

        if let Some(owner_id) = self.native_registry.owner_of(agent, native_id) {
            if owner_id != requester_pane_id {
                return Err(self.pane_owner_label(owner_id));
            }
        }
        Ok(())
    }

    fn enqueue_staggered_wakes(&mut self, pane_ids: Vec<String>, strategy: WakeStrategy) {
        for pid in pane_ids {
            if !self.wake_queue.iter().any(|(existing, _)| existing == &pid) {
                self.wake_queue.push_back((pid, strategy));
            }
        }
    }

    fn process_wake_queue(&mut self, ctx: &Context) {
        if self.wake_queue.is_empty() {
            self.next_wake_at = None;
            return;
        }
        let now = Instant::now();
        if self.next_wake_at.is_none_or(|t| now >= t) {
            let mut woke_any = false;
            while let Some((pid, strategy)) = self.wake_queue.pop_front() {
                let focus_after = self.wake_queue.is_empty();
                if self.wake_pane(ctx, &pid, strategy, focus_after) {
                    woke_any = true;
                    break;
                }
            }
            if self.wake_queue.is_empty() {
                self.next_wake_at = None;
            } else if woke_any {
                self.next_wake_at = Some(Instant::now() + Duration::from_millis(250));
            }
        }
        if !self.wake_queue.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn start_fresh_clear_dormant(&mut self, ctx: &Context) {
        self.wake_queue.clear();
        self.next_wake_at = None;
        let has_any_live = self.ws_mgr.workspaces.iter().any(|ws| {
            ws.panes
                .values()
                .any(|p| matches!(p.lifecycle, PaneLifecycle::Live))
        });
        if !has_any_live {
            self.drag_state = DragSnapState::default();
            self.pane_ui.clear();
            self.pending_briefs.clear();
            self.native_registry = LiveNativeSessionRegistry::default();
            self.ws_mgr = WorkspaceManager::new();
            self.task_mgr.clear_all_runtime_links();
            self.session_store.prune_stale_snapshots(&[]);
            self.persist_session_state(false);
            self.show_toast("Cleared restored sessions — starting fresh", false);
            return;
        }
        let dormant_ids: Vec<(String, String)> = self
            .ws_mgr
            .workspaces
            .iter()
            .flat_map(|ws| {
                ws.panes
                    .values()
                    .filter(|p| matches!(p.lifecycle, PaneLifecycle::Dormant { .. }))
                    .map(|p| (ws.id.clone(), p.id.clone()))
            })
            .collect();
        let prev_active_ws = self.ws_mgr.active_workspace_id.clone();
        for (ws_id, pid) in dormant_ids {
            self.ws_mgr.active_workspace_id = ws_id;
            self.remove_pane_with_cleanup(ctx, &pid);
        }
        if self.ws_mgr.has_workspace(&prev_active_ws) {
            self.ws_mgr.active_workspace_id = prev_active_ws;
        }
        self.session_dirty = true;
        self.show_toast("Cleared dormant sessions", false);
    }

    fn wake_pane(
        &mut self,
        ctx: &Context,
        pane_id: &str,
        strategy: WakeStrategy,
        focus_after: bool,
    ) -> bool {
        let Some(pane) = self.find_pane_across_workspaces(pane_id) else {
            return false;
        };
        if !matches!(pane.lifecycle, PaneLifecycle::Dormant { .. }) {
            return false;
        }

        let target_native_id = match strategy {
            WakeStrategy::Resume => pane
                .native
                .as_ref()
                .filter(|n| is_valid_native_session_id(pane.agent, &n.id))
                .map(|n| n.id.clone())
                .or_else(|| extract_explicit_native_id(pane.agent, &pane.args)),
            WakeStrategy::Fresh | WakeStrategy::Shell => None,
        };
        if let Some(ref nid) = target_native_id {
            if let Err(owner_label) =
                self.check_native_session_available(pane.agent, nid, &pane.id)
            {
                self.audit_logger.log(
                    AuditEventKind::PolicyBlock,
                    pane.agent.display_name(),
                    &pane.cwd,
                    RiskLevel::Medium,
                    pane.policy,
                    format!(
                        "Refused duplicate native session wake for {} (already running in {owner_label})",
                        pane.id
                    ),
                );
                self.show_toast(
                    format!("Refused: session already running in {owner_label}"),
                    true,
                );
                return false;
            }
        }

        let resolved_profile = if strategy == WakeStrategy::Shell || pane.agent == AgentType::Custom {
            None
        } else {
            pane.profile_id
                .as_deref()
                .filter(|pid| self.profile_mgr.get(pid).is_some())
                .map(|s| s.to_string())
        };

        let mut fresh_native = None;
        let (spawn_agent, spawn_args) = match strategy {
            WakeStrategy::Resume => (pane.agent, resolve_wake_resume_args(&pane)),
            WakeStrategy::Fresh => {
                let args = if pane.args.is_empty() && pane.agent != AgentType::Custom {
                    self.profile_mgr
                        .resolved_launch_args(pane.profile_id.as_deref())
                } else {
                    pane.args.clone()
                };
                let (launch_args, native_ref) = prepare_fresh_launch_args_and_native(
                    pane.agent,
                    &args,
                    pane_display_name(&pane),
                    resolved_profile.as_deref(),
                );
                fresh_native = native_ref;
                (pane.agent, launch_args)
            }
            WakeStrategy::Shell => (AgentType::Custom, Vec::new()),
        };

        let scoped_env = self.profile_mgr.scoped_env(resolved_profile.as_deref());
        let env_paths = DiscoverEnvPaths::from_env(&scoped_env);
        let spawn_at_ms = chrono::Utc::now().timestamp_millis();

        match self
            .pty_mgr
            .spawn(spawn_agent, &pane.cwd, &spawn_args, scoped_env, 100, 30)
        {
            Ok(sess) => {
                let sid = sess.id.clone();
                let is_fb = sess.is_fallback_shell;
                let fb_reason = sess.fallback_reason.clone();
                let now_ts = chrono::Utc::now().timestamp();
                self.cancel_native_discovery(&pane.id);
                self.native_registry.release_pane(&pane.id);
                self.ws_mgr.mark_pane_live(&pane.id, sid.clone());
                let mut needs_discovery = false;
                let mut acquired_native_id = None;
                for ws in &mut self.ws_mgr.workspaces {
                    if let Some(p) = ws.panes.get_mut(&pane.id) {
                        p.last_active_at = Some(now_ts);
                        match strategy {
                            WakeStrategy::Shell => {
                                p.agent = AgentType::Custom;
                                p.title = AgentType::Custom.short_badge().to_string();
                                p.profile_id = None;
                                p.profile_alias = None;
                                p.args = Vec::new();
                                p.native = None;
                            }
                            WakeStrategy::Fresh => {
                                p.native = if is_fb { None } else { fresh_native };
                                if let Some(ref n) = p.native {
                                    acquired_native_id = Some(n.id.clone());
                                }
                            }
                            WakeStrategy::Resume => {
                                acquired_native_id = target_native_id.clone();
                            }
                        }
                        needs_discovery = !is_fb && p.native.is_none();
                        break;
                    }
                }
                if let Some(ref nid) = acquired_native_id {
                    let _ = self
                        .native_registry
                        .try_acquire(spawn_agent, nid, &pane.id);
                }
                if needs_discovery {
                    self.schedule_native_discovery(
                        sid,
                        DiscoverCtx {
                            pane_id: pane.id.clone(),
                            agent: spawn_agent,
                            cwd: pane.cwd.clone(),
                            profile_id: resolved_profile,
                            spawn_at: spawn_at_ms / 1000,
                            spawn_at_ms,
                            env_paths,
                        },
                    );
                }
                self.audit_logger.log(
                    AuditEventKind::SessionSpawn,
                    spawn_agent.display_name(),
                    &pane.cwd,
                    RiskLevel::Low,
                    pane.policy,
                    format!("Woke dormant pane {} ({strategy:?})", pane.id),
                );
                if let Some(reason) = fb_reason {
                    self.show_toast(
                        format!(
                            "Failed to start '{}' ({reason}) — opened fallback system shell",
                            spawn_agent.as_str()
                        ),
                        true,
                    );
                } else if is_fb {
                    self.show_toast(
                        format!(
                            "'{}' CLI not found on PATH — opened fallback system shell",
                            spawn_agent.as_str()
                        ),
                        false,
                    );
                }
                self.session_dirty = true;
                if focus_after && self.mode == WorkspaceMode::Code && !self.any_modal_open() {
                    ctx.memory_mut(|m| m.request_focus(terminal_canvas_id(&pane.id)));
                }
                true
            }
            Err(e) => {
                self.show_toast(e, true);
                false
            }
        }
    }

    fn open_in_external_editor(&self, target: &Path, line: usize, col: Option<usize>) -> Result<(), String> {
        let ed = self.task_mgr.settings.external_editor.trim();
        if ed.is_empty() {
            return Err("No external editor configured".to_string());
        }
        if ed.chars().any(|c| {
            matches!(
                c,
                '&' | '|' | '<' | '>' | '^' | '%' | '!' | ';' | '$' | '\n' | '\r' | '\0' | '"'
            )
        }) {
            return Err("Rejected unsafe characters in external editor setting".to_string());
        }

        let resolved_bin = if Path::new(ed).is_file() {
            ed.to_string()
        } else if let Some(found) = resolve_binary_path(ed) {
            found
        } else {
            return Err(format!("External editor '{ed}' was not found on PATH"));
        };

        let stem = Path::new(&resolved_bin)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let target_str = target.to_string_lossy().to_string();
        let goto_arg = format!("{target_str}:{line}:{}", col.unwrap_or(1));
        let args: Vec<String> = if matches!(stem.as_str(), "code" | "cursor" | "windsurf" | "codium") {
            vec!["--goto".to_string(), goto_arg]
        } else {
            vec![target_str]
        };

        #[cfg(target_os = "windows")]
        {
            let lower = resolved_bin.to_ascii_lowercase();
            if lower.ends_with(".cmd") || lower.ends_with(".bat") {
                validate_batch_safe_args(&resolved_bin, &args)?;
                let mut cmd = std::process::Command::new(system32_exe("cmd.exe"));
                cmd.args(["/D", "/S", "/C", "call", &resolved_bin]);
                for a in &args {
                    cmd.arg(a);
                }
                apply_no_window(&mut cmd);
                cmd.spawn()
                    .map(|_| ())
                    .map_err(|e| format!("Failed launching editor: {e}"))
            } else {
                let mut cmd = std::process::Command::new(&resolved_bin);
                cmd.args(&args);
                apply_no_window(&mut cmd);
                cmd.spawn()
                    .map(|_| ())
                    .map_err(|e| format!("Failed launching editor: {e}"))
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::process::Command::new(&resolved_bin)
                .args(&args)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Failed launching editor: {e}"))
        }
    }

    fn open_file_link_target(
        &mut self,
        path: &str,
        line: usize,
        col: Option<usize>,
        external: bool,
    ) {
        let cur_cwd = self.active_cwd();
        let mut resolved = resolve_link_file(&cur_cwd, path);
        let mut base_cwd = cur_cwd.clone();
        if resolved.is_none() {
            for pn in self.ws_mgr.active().panes.values() {
                if let Some(found) = resolve_link_file(&pn.cwd, path) {
                    resolved = Some(found);
                    base_cwd = pn.cwd.clone();
                    break;
                }
            }
        }

        let Some(file_path) = resolved else {
            self.show_toast(format!("File link not found in workspace: {path}"), true);
            return;
        };

        if external && !self.task_mgr.settings.external_editor.trim().is_empty() {
            match self.open_in_external_editor(&file_path, line, col) {
                Ok(()) => {
                    self.show_toast(
                        format!(
                            "Opened {}:{line} in {}",
                            file_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(path),
                            self.task_mgr.settings.external_editor.trim()
                        ),
                        false,
                    );
                    return;
                }
                Err(e) => {
                    self.show_toast(e, true);
                }
            }
        }

        const MAX_PREVIEW_BYTES: usize = 512 * 1024;
        let Ok(raw_bytes) = std::fs::read(&file_path) else {
            self.show_toast(format!("Failed reading file: {}", file_path.display()), true);
            return;
        };
        if raw_bytes.contains(&0) {
            self.show_toast("Binary file cannot be previewed inline", true);
            return;
        }
        let truncated = raw_bytes.len() > MAX_PREVIEW_BYTES;
        let slice = if truncated {
            &raw_bytes[..MAX_PREVIEW_BYTES]
        } else {
            &raw_bytes[..]
        };
        let mut content = String::from_utf8_lossy(slice).into_owned();
        if truncated {
            content.push_str("\n... [preview truncated at 512 KB]");
        }
        let display_rel = file_path
            .strip_prefix(&base_cwd)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| file_path.to_string_lossy().to_string());

        self.git_ui.diff_confirm_discard = false;
        self.git_ui.diff_modal = Some(DiffModalState::from_file_preview(
            base_cwd,
            display_rel,
            content,
            Some(line),
        ));
    }

    fn cycle_landmark_region(&mut self, ctx: &Context, reverse: bool) {
        self.landmark_cycled_this_frame = true;
        let drawer_open = self.is_scratchpad_open || self.is_git_open;
        let mut regions: Vec<usize> = vec![0, 1, 2];
        if drawer_open {
            regions.push(3);
        }

        let current_region = if ctx
            .memory(|m| m.focused())
            .is_some_and(|fid| self.is_any_terminal_canvas_id(fid))
        {
            2
        } else {
            self.landmark_focus_idx
        };

        let cur_pos = regions.iter().position(|&r| r == current_region).unwrap_or(2);
        let next_pos = if reverse {
            (cur_pos + regions.len() - 1) % regions.len()
        } else {
            (cur_pos + 1) % regions.len()
        };
        let target_region = regions[next_pos];
        self.landmark_focus_idx = target_region;

        let screen = ctx.screen_rect();
        let sb_max_x = if self.sidebar_collapsed { 62.0 } else { 256.0 };
        let drawer_min_x = (screen.right() - 420.0).max(sb_max_x + 120.0);

        if target_region == 2 && self.mode == WorkspaceMode::Code {
            if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                let target_id = terminal_canvas_id(&pid);
                ctx.memory_mut(|m| {
                    if let Some(old) = m.focused() {
                        if old != target_id {
                            m.surrender_focus(old);
                        }
                    }
                    m.request_focus(target_id);
                });
                return;
            }
        }

        let target_id: Option<egui::Id> = ctx.viewport(|vp| {
            let mut candidates: Vec<(f32, f32, egui::Id)> = Vec::new();
            for (layer, rects) in vp.prev_pass.widgets.layers() {
                if !matches!(layer.order, Order::Background | Order::Middle) {
                    continue;
                }
                for w in rects {
                    if !w.enabled || !w.sense.is_focusable() || !w.interact_rect.is_positive() {
                        continue;
                    }
                    let r = w.interact_rect;
                    let c = r.center();
                    let matches_region = match target_region {
                        0 => c.y <= 46.0 && r.height() <= 42.0 && r.width() <= 350.0,
                        1 => {
                            c.x < sb_max_x
                                && r.top() >= 44.0
                                && r.width() <= sb_max_x
                                && r.height() <= 80.0
                        }
                        2 => {
                            c.x >= sb_max_x
                                && (!drawer_open || c.x < drawer_min_x)
                                && r.top() >= 44.0
                                && r.width() <= 600.0
                                && r.height() <= 120.0
                        }
                        3 => {
                            drawer_open
                                && c.x >= drawer_min_x
                                && r.top() >= 44.0
                                && r.width() <= 450.0
                                && r.height() <= 120.0
                        }
                        _ => false,
                    };
                    if matches_region {
                        let primary_sort = if target_region == 0 { c.x } else { c.y };
                        let secondary_sort = if target_region == 0 { c.y } else { c.x };
                        candidates.push((primary_sort, secondary_sort, w.id));
                    }
                }
            }
            candidates.sort_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then_with(|| a.1.total_cmp(&b.1))
            });
            candidates.first().map(|(_, _, id)| *id)
        });

        if let Some(id) = target_id {
            ctx.memory_mut(|m| {
                if let Some(old) = m.focused() {
                    if old != id {
                        m.surrender_focus(old);
                    }
                }
                m.request_focus(id);
            });
        }
    }

    fn remove_pane_with_cleanup(&mut self, ctx: &Context, pane_id: &str) {
        let term_id = terminal_canvas_id(pane_id);
        ctx.memory_mut(|m| {
            if m.focused() == Some(term_id) {
                m.surrender_focus(term_id);
            }
        });
        self.drag_state = DragSnapState::default();
        if self.rename_popup.open && self.rename_popup.pane_id == pane_id {
            self.rename_popup.close();
        }
        self.pane_ui.remove(pane_id);
        self.pending_briefs.retain(|pb| pb.pane_id != pane_id);
        self.wake_queue.retain(|(pid, _)| pid != pane_id);
        self.native_registry.release_pane(pane_id);
        self.cancel_native_discovery(pane_id);
        self.task_mgr.clear_links_for_pane(pane_id);
        self.session_store.remove_pane_snapshot(pane_id);
        if let Some(sid) = self.ws_mgr.remove_pane(pane_id) {
            self.pty_mgr.kill(&sid);
        }
        self.session_dirty = true;
    }

    fn delete_workspace_with_cleanup(&mut self, ctx: &Context, ws_id: &str) {
        if self.ws_mgr.workspaces.len() <= 1 {
            return;
        }
        if let Some(ws) = self.ws_mgr.workspaces.iter().find(|w| w.id == ws_id) {
            let pane_ids: Vec<String> = ws.panes.keys().cloned().collect();
            ctx.memory_mut(|m| {
                if let Some(fid) = m.focused() {
                    if pane_ids.iter().any(|pid| terminal_canvas_id(pid) == fid) {
                        m.surrender_focus(fid);
                    }
                }
            });
            for pid in &pane_ids {
                if self.rename_popup.open && self.rename_popup.pane_id == *pid {
                    self.rename_popup.close();
                }
                self.pane_ui.remove(pid);
                self.session_store.remove_pane_snapshot(pid);
                self.wake_queue.retain(|(queued, _)| queued != pid);
                self.native_registry.release_pane(pid);
                self.cancel_native_discovery(pid);
            }
            self.pending_briefs
                .retain(|pb| !pane_ids.iter().any(|pid| pid == &pb.pane_id));
        }
        self.drag_state = DragSnapState::default();
        if self
            .renaming_ws
            .as_ref()
            .is_some_and(|(rid, _)| rid == ws_id)
        {
            self.renaming_ws = None;
        }
        self.task_mgr.clear_links_for_workspace(ws_id);
        let sids = self.ws_mgr.delete_workspace(ws_id);
        self.pty_mgr.kill_batch(&sids);
        self.session_dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_pane_in_workspace(
        &mut self,
        target_ws_id: Option<&str>,
        agent: AgentType,
        profile_id: Option<String>,
        cwd: &str,
        worktree_branch: Option<String>,
        args: Vec<String>,
        split_dir: SplitDirection,
    ) -> Option<(String, String)> {
        self.spawn_pane_splitting_target(
            target_ws_id,
            None,
            agent,
            profile_id,
            cwd,
            worktree_branch,
            args,
            split_dir,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_pane_splitting_target(
        &mut self,
        target_ws_id: Option<&str>,
        explicit_split_target: Option<&str>,
        agent: AgentType,
        profile_id: Option<String>,
        cwd: &str,
        worktree_branch: Option<String>,
        args: Vec<String>,
        split_dir: SplitDirection,
    ) -> Option<(String, String)> {
        let profile_sel = match profile_id {
            Some(pid) => ProfileSelection::Explicit(Some(pid)),
            None => ProfileSelection::AutoDefault,
        };
        let default_policy = self.task_mgr.settings.default_policy;
        self.spawn_pane_with_selection(
            target_ws_id,
            explicit_split_target,
            agent,
            profile_sel,
            cwd,
            worktree_branch,
            args,
            split_dir,
            default_policy,
            None,
            None,
            false,
        )
        .map(|(pane_id, sid, _)| (pane_id, sid))
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_pane_with_selection(
        &mut self,
        target_ws_id: Option<&str>,
        explicit_split_target: Option<&str>,
        agent: AgentType,
        profile_sel: ProfileSelection,
        cwd: &str,
        worktree_branch: Option<String>,
        args: Vec<String>,
        split_dir: SplitDirection,
        policy: ExecutionPolicy,
        base_branch: Option<String>,
        custom_name: Option<String>,
        preserve_existing_toast: bool,
    ) -> Option<(String, String, bool)> {
        let resolved_ws_id = target_ws_id.unwrap_or(&self.ws_mgr.active_workspace_id);
        if !self.ws_mgr.has_workspace(resolved_ws_id) {
            self.show_toast("Target workspace no longer exists — cancelled spawn", true);
            return None;
        }

        let resolved_profile = match profile_sel {
            ProfileSelection::Explicit(p) => {
                if agent == AgentType::Custom {
                    None
                } else {
                    p
                }
            }
            ProfileSelection::AutoDefault => {
                if agent == AgentType::Custom {
                    None
                } else {
                    self.profile_mgr.default_for(agent).map(|p| p.id)
                }
            }
        }
        .filter(|pid| self.profile_mgr.get(pid).is_some());

        let profile_alias = resolved_profile
            .as_deref()
            .and_then(|pid| self.profile_mgr.get(pid))
            .map(|p| p.alias);

        let mut final_args = if agent == AgentType::Custom {
            Vec::new()
        } else {
            self.profile_mgr
                .resolved_launch_args(resolved_profile.as_deref())
        };
        let caller_has_model = args
            .iter()
            .any(|a| a == "--model" || a == "-m" || a.starts_with("--model="));
        if caller_has_model && final_args.len() >= 2 && final_args[0] == "--model" {
            final_args.drain(0..2);
        }
        final_args.extend(args);

        let explicit_native_id = extract_explicit_native_id(agent, &final_args);
        if let Some(ref nid) = explicit_native_id {
            if let Err(owner_label) = self.check_native_session_available(agent, nid, "") {
                self.audit_logger.log(
                    AuditEventKind::PolicyBlock,
                    agent.display_name(),
                    cwd,
                    RiskLevel::Medium,
                    policy,
                    format!(
                        "Refused duplicate native session launch (already running in {owner_label})"
                    ),
                );
                self.show_toast(
                    format!("Refused: session already running in {owner_label}"),
                    true,
                );
                return None;
            }
        }

        let (planned_name, planned_handle) = match resolve_spawn_identity(
            &self.ws_mgr.workspaces,
            agent,
            custom_name.as_deref(),
        ) {
            Ok(pair) => pair,
            Err(e) => {
                self.show_toast(e.to_string(), true);
                return None;
            }
        };
        let (launch_args, pre_assigned_native) = prepare_fresh_launch_args_and_native(
            agent,
            &final_args,
            &planned_name,
            resolved_profile.as_deref(),
        );

        let scoped_env = self.profile_mgr.scoped_env(resolved_profile.as_deref());
        let env_paths = DiscoverEnvPaths::from_env(&scoped_env);
        let spawn_at_ms = chrono::Utc::now().timestamp_millis();
        match self.pty_mgr.spawn(agent, cwd, &launch_args, scoped_env, 100, 30) {
            Ok(sess) => {
                let title = match &profile_alias {
                    Some(al) => format!("{} [{al}]", agent.short_badge()),
                    None => agent.short_badge().to_string(),
                };
                self.fallback_cwd = sess.cwd.clone();
                let sid = sess.id.clone();
                let is_fb = sess.is_fallback_shell;
                let fb_reason = sess.fallback_reason.clone();
                let resolved_profile_copy = resolved_profile.clone();
                let pane_id = self.ws_mgr.insert_pane_splitting_target(
                    target_ws_id,
                    explicit_split_target,
                    sid.clone(),
                    agent,
                    title,
                    resolved_profile,
                    profile_alias,
                    sess.cwd.clone(),
                    final_args,
                    split_dir,
                );

                let needs_discovery = !is_fb && pre_assigned_native.is_none();
                let acquired_native_id = if is_fb {
                    None
                } else {
                    pre_assigned_native
                        .as_ref()
                        .map(|n| n.id.clone())
                        .or(explicit_native_id)
                };
                if let Some(ref nid) = acquired_native_id {
                    let _ = self.native_registry.try_acquire(agent, nid, &pane_id);
                }
                let ws_id = target_ws_id
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| self.ws_mgr.active_workspace_id.clone());
                if let Some(ws) = self.ws_mgr.workspaces.iter_mut().find(|w| w.id == ws_id) {
                    if let Some(p) = ws.panes.get_mut(&pane_id) {
                        p.worktree_branch = worktree_branch.clone();
                        p.policy = policy;
                        p.base_branch = base_branch;
                        p.custom_title = Some(planned_name);
                        p.role_alias = Some(planned_handle);
                        p.native = if is_fb { None } else { pre_assigned_native };
                        p.last_active_at = Some(chrono::Utc::now().timestamp());
                    }
                }
                if needs_discovery {
                    self.schedule_native_discovery(
                        sid.clone(),
                        DiscoverCtx {
                            pane_id: pane_id.clone(),
                            agent,
                            cwd: sess.cwd.clone(),
                            profile_id: resolved_profile_copy,
                            spawn_at: spawn_at_ms / 1000,
                            spawn_at_ms,
                            env_paths,
                        },
                    );
                }

                self.audit_logger.log(
                    AuditEventKind::SessionSpawn,
                    agent.display_name(),
                    &sess.cwd,
                    if policy == ExecutionPolicy::Unrestricted {
                        RiskLevel::Medium
                    } else {
                        RiskLevel::Low
                    },
                    policy,
                    format!(
                        "Spawned {} pane {pane_id}{}",
                        agent.short_badge(),
                        worktree_branch
                            .as_deref()
                            .map(|b| format!(" on {b}"))
                            .unwrap_or_default()
                    ),
                );
                self.session_dirty = true;

                if !preserve_existing_toast {
                    if let Some(reason) = fb_reason {
                        self.show_toast(
                            format!(
                                "Failed to start '{}' ({reason}) — opened fallback system shell",
                                agent.as_str()
                            ),
                            true,
                        );
                    } else if is_fb {
                        self.show_toast(
                            format!(
                                "'{}' CLI not found on PATH — opened fallback system shell",
                                agent.as_str()
                            ),
                            false,
                        );
                    }
                }

                self.git_worker.send(GitRequest::Refresh {
                    cwd: sess.cwd.clone(),
                });
                Some((pane_id, sid, is_fb))
            }
            Err(e) => {
                self.show_toast(e, true);
                None
            }
        }
    }

    fn launch_squad_preset(&mut self, preset: SquadPreset) {
        let cwd = self.active_cwd();
        self.mode = WorkspaceMode::Code;
        match preset {
            SquadPreset::PairAgyClaude => {
                self.spawn_pane_in_workspace(
                    None,
                    AgentType::Agy,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                );
                self.spawn_pane_in_workspace(
                    None,
                    AgentType::Claude,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                );
                self.ws_mgr.equalize_splits();
                self.show_toast("Deployed Pair Squad (AGY + Claude)", false);
            }
            SquadPreset::TriadFullStack => {
                self.spawn_pane_in_workspace(
                    None,
                    AgentType::Agy,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                );
                self.spawn_pane_in_workspace(
                    None,
                    AgentType::Claude,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                );
                self.spawn_pane_in_workspace(
                    None,
                    AgentType::OpenCode,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Vertical,
                );
                self.ws_mgr.equalize_splits();
                self.show_toast("Deployed Full-Stack Triad", false);
            }
            SquadPreset::QuadSwarm => {
                if let Some((p1, _)) = self.spawn_pane_in_workspace(
                    None,
                    AgentType::Agy,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                ) {
                    if let Some((p2, _)) = self.spawn_pane_in_workspace(
                        None,
                        AgentType::Claude,
                        None,
                        &cwd,
                        None,
                        Vec::new(),
                        SplitDirection::Horizontal,
                    ) {
                        self.spawn_pane_splitting_target(
                            None,
                            Some(&p1),
                            AgentType::Agy,
                            None,
                            &cwd,
                            None,
                            Vec::new(),
                            SplitDirection::Vertical,
                        );
                        self.spawn_pane_splitting_target(
                            None,
                            Some(&p2),
                            AgentType::Claude,
                            None,
                            &cwd,
                            None,
                            Vec::new(),
                            SplitDirection::Vertical,
                        );
                        self.ws_mgr.equalize_splits();
                    }
                }
                self.show_toast("Deployed 4× Swarm Grid", false);
            }
        }
    }

    fn dispatch_kanban_task(&mut self, ctx: &Context, task: AgentTask) {
        let base_cwd = self.active_cwd();
        let ws_id = self.ws_mgr.active_workspace_id.clone();
        let policy = self.task_mgr.settings.default_policy;

        if task.isolate_worktree {
            self.board_ui.dispatching_ids.insert(task.id.clone());
            let (tx, rx) = mpsc::channel();
            let task_id = task.id.clone();
            self.worktree_jobs.push(PendingWorktreeJob {
                task_id: Some(task_id.clone()),
                rx,
            });
            let cwd_c = base_cwd.clone();
            let slug_c = task.title.clone();
            let base_br_c = task.base_branch.clone();
            let ctx_c = ctx.clone();
            let agent = task.agent;
            self.audit_logger.log(
                AuditEventKind::WorktreeOp,
                agent.display_name(),
                &base_cwd,
                RiskLevel::Low,
                policy,
                format!("Provisioning Kanban worktree for '{}'", task.title),
            );
            self.show_toast("Provisioning isolated Git worktree...", false);
            if let Err(e) = std::thread::Builder::new()
                .name("aqro-worktree-provision".into())
                .spawn(move || {
                    let outcome =
                        provision_git_worktree_from(&cwd_c, &slug_c, base_br_c.as_deref());
                    let _ = tx.send(WorktreeJobResult {
                        ws_id,
                        custom_name: None,
                        agent,
                        profile_sel: ProfileSelection::AutoDefault,
                        base_cwd: cwd_c,
                        args: Vec::new(),
                        split_dir: SplitDirection::Horizontal,
                        policy,
                        base_branch: base_br_c,
                        kanban_task: Some(task),
                        pending_brief_text: None,
                        outcome,
                    });
                    ctx_c.request_repaint();
                })
            {
                self.worktree_jobs.pop();
                self.board_ui.dispatching_ids.remove(&task_id);
                self.show_toast(format!("Failed spawning worktree thread: {e}"), true);
            }
            return;
        }

        self.finish_kanban_spawn(ws_id, task, &base_cwd, base_cwd.clone(), None, false);
    }

    fn finish_kanban_spawn(
        &mut self,
        ws_id: String,
        task: AgentTask,
        base_cwd: &str,
        target_cwd: String,
        wt_branch: Option<String>,
        preserve_existing_toast: bool,
    ) {
        let policy = self.task_mgr.settings.default_policy;
        let base_branch = task.base_branch.clone();
        if let Some((pane_id, session_id, is_fb)) = self.spawn_pane_with_selection(
            Some(&ws_id),
            None,
            task.agent,
            ProfileSelection::AutoDefault,
            &target_cwd,
            wt_branch.clone(),
            Vec::new(),
            SplitDirection::Horizontal,
            policy,
            base_branch,
            None,
            preserve_existing_toast,
        ) {
            let wt_record = if wt_branch.is_some()
                || normalize_key(&target_cwd) != normalize_key(base_cwd)
            {
                Some(target_cwd)
            } else {
                None
            };
            self.task_mgr
                .attach_dispatch(&task.id, ws_id, pane_id.clone(), wt_record);
            if let Some(ref br) = wt_branch {
                if let Some(t) = self.task_mgr.tasks.iter_mut().find(|t| t.id == task.id) {
                    t.worktree_branch = Some(br.clone());
                    self.task_mgr.save_tasks();
                }
            }

            let formatted_brief = format!(
                "Task: {}\n\n{}",
                task.title.trim(),
                task.brief.trim()
            );
            if task.agent == AgentType::Custom {
                self.append_brief_to_scratchpad(&formatted_brief, false);
                self.mode = WorkspaceMode::Code;
                return;
            }
            let now = Instant::now();
            self.pending_briefs.push(PendingBrief {
                session_id,
                pane_id,
                brief: formatted_brief,
                min_ready_at: now + Duration::from_millis(1200),
                deadline_at: now + Duration::from_secs(7),
            });

            self.mode = WorkspaceMode::Code;
            self.session_dirty = true;
            if !preserve_existing_toast && !is_fb {
                self.show_toast(
                    format!("Dispatched {} on '{}'", task.agent.short_badge(), task.title),
                    false,
                );
            }
        }
    }

    fn split_pane(&mut self, target_pane_id: Option<&str>, dir: SplitDirection) {
        let source_pane = target_pane_id
            .and_then(|tid| self.ws_mgr.active().panes.get(tid))
            .or_else(|| self.ws_mgr.active_pane())
            .cloned();

        let (agent, prof_sel, cwd, policy, base_branch) = match source_pane {
            Some(p) => (
                p.agent,
                ProfileSelection::Explicit(p.profile_id),
                p.cwd,
                p.policy,
                p.base_branch,
            ),
            None => (
                AgentType::Agy,
                ProfileSelection::AutoDefault,
                self.active_cwd(),
                self.task_mgr.settings.default_policy,
                None,
            ),
        };
        self.spawn_pane_with_selection(
            None,
            target_pane_id,
            agent,
            prof_sel,
            &cwd,
            None,
            Vec::new(),
            dir,
            policy,
            base_branch,
            None,
            false,
        );
    }

    fn restart_pane(&mut self, ctx: &Context, pane_id: &str) {
        let Some(pane) = self.ws_mgr.active().panes.get(pane_id).cloned() else {
            return;
        };
        let before_briefs = self.pending_briefs.len();
        self.pending_briefs
            .retain(|pb| pb.session_id != pane.session_id && pb.pane_id != pane_id);
        let dropped_brief = self.pending_briefs.len() != before_briefs;

        self.pane_ui.remove(pane_id);
        self.native_registry.release_pane(pane_id);
        self.cancel_native_discovery(pane_id);
        self.task_mgr.clear_links_for_pane(pane_id);
        self.pty_mgr.kill(&pane.session_id);

        let resolved_profile = if pane.agent == AgentType::Custom {
            None
        } else {
            pane.profile_id
                .as_deref()
                .filter(|pid| self.profile_mgr.get(pid).is_some())
                .map(|s| s.to_string())
        };
        let env = self.profile_mgr.scoped_env(resolved_profile.as_deref());
        let env_paths = DiscoverEnvPaths::from_env(&env);
        let spawn_at_ms = chrono::Utc::now().timestamp_millis();
        let (restart_args, pre_assigned_native) = prepare_fresh_launch_args_and_native(
            pane.agent,
            &pane.args,
            pane_display_name(&pane),
            resolved_profile.as_deref(),
        );
        match self
            .pty_mgr
            .spawn(pane.agent, &pane.cwd, &restart_args, env, 100, 30)
        {
            Ok(new_sess) => {
                let is_fb = new_sess.is_fallback_shell;
                let fb_reason = new_sess.fallback_reason.clone();
                let needs_discovery = !is_fb && pre_assigned_native.is_none();
                let acquired_native_id = if is_fb {
                    None
                } else {
                    pre_assigned_native
                        .as_ref()
                        .map(|n| n.id.clone())
                        .or_else(|| extract_explicit_native_id(pane.agent, &pane.args))
                };
                if let Some(ref nid) = acquired_native_id {
                    let _ = self.native_registry.try_acquire(pane.agent, nid, pane_id);
                }
                if let Some(p) = self.ws_mgr.active_mut().panes.get_mut(pane_id) {
                    p.session_id = new_sess.id.clone();
                    p.lifecycle = PaneLifecycle::Live;
                    p.native = if is_fb { None } else { pre_assigned_native };
                    p.last_active_at = Some(chrono::Utc::now().timestamp());
                }
                if needs_discovery {
                    self.schedule_native_discovery(
                        new_sess.id.clone(),
                        DiscoverCtx {
                            pane_id: pane_id.to_string(),
                            agent: pane.agent,
                            cwd: pane.cwd.clone(),
                            profile_id: resolved_profile,
                            spawn_at: spawn_at_ms / 1000,
                            spawn_at_ms,
                            env_paths,
                        },
                    );
                }
                self.audit_logger.log(
                    AuditEventKind::SessionSpawn,
                    pane.agent.display_name(),
                    &pane.cwd,
                    RiskLevel::Low,
                    pane.policy,
                    format!("Restarted pane {pane_id}"),
                );
                self.session_dirty = true;
                if dropped_brief {
                    self.show_toast(
                        "Pane restarted before Kanban brief was delivered — task unlinked",
                        true,
                    );
                } else if let Some(reason) = fb_reason {
                    self.show_toast(
                        format!(
                            "Failed to start '{}' ({reason}) — opened fallback system shell",
                            pane.agent.as_str()
                        ),
                        true,
                    );
                } else if is_fb {
                    self.show_toast(
                        format!(
                            "'{}' CLI not found on PATH — opened fallback system shell",
                            pane.agent.as_str()
                        ),
                        false,
                    );
                }
                if self.mode == WorkspaceMode::Code && !self.any_modal_open() {
                    ctx.memory_mut(|m| m.request_focus(terminal_canvas_id(pane_id)));
                }
            }
            Err(e) => self.show_toast(e, true),
        }
    }

    fn jump_to_pane(&mut self, ws_id: &str, pane_id: &str) {
        if self.ws_mgr.active_workspace_id != ws_id {
            self.drag_state = DragSnapState::default();
            self.renaming_ws = None;
        }
        self.ws_mgr.switch_workspace(ws_id);
        self.ws_mgr.focus_pane(pane_id);
        if self.mode == WorkspaceMode::Board {
            self.mode = WorkspaceMode::Code;
        }
        self.session_dirty = true;
    }

    /// Snapshot of every live pane for the background attention watcher.
    fn attention_targets(&self) -> Vec<WatchTarget> {
        let mut out = Vec::new();
        for ws in &self.ws_mgr.workspaces {
            for pane in ws.panes.values() {
                if pane.session_id.is_empty() {
                    continue;
                }
                let Some(sess) = self.pty_mgr.get(&pane.session_id) else {
                    continue;
                };
                out.push(WatchTarget {
                    session: std::sync::Arc::downgrade(&sess),
                    session_id: pane.session_id.clone(),
                    ws_id: ws.id.clone(),
                    pane_id: pane.id.clone(),
                    name: pane_display_name(pane).to_string(),
                    agent: pane.agent,
                    is_fallback_shell: sess.is_fallback_shell,
                    folder: Path::new(&pane.cwd)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                });
            }
        }
        out
    }

    /// Per-frame bridge to the attention system: focus state, settings, targets, bubble, jumps.
    fn sync_attention(&mut self, ctx: &Context) {
        let (focused, minimized) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.focused.unwrap_or(true), vp.minimized.unwrap_or(false))
        });
        if self.attention.wants_targets() {
            let targets = self.attention_targets();
            self.attention.publish_targets(targets);
        }
        let cfg = notify_config(&self.task_mgr.settings);
        let out = self.attention.frame(ctx, focused && !minimized, cfg);
        if let Some((ws_id, pane_id)) = out.jump {
            if self.find_pane_across_workspaces(&pane_id).is_some() {
                self.close_non_quit_modals();
                self.jump_to_pane(&ws_id, &pane_id);
            }
        }
        if let Some(center) = out.save_bubble_center {
            self.task_mgr.settings.bubble_center = Some(center);
            self.task_mgr.save_settings();
        }
    }

    fn open_launcher(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        self.close_non_quit_modals();
        self.agent_detector.refresh_async();
        self.launcher.name.clear();
        self.launcher.cwd = self.active_cwd();
        self.launcher.policy = self.task_mgr.settings.default_policy;
        self.launcher.profile_id = if self.launcher.agent == AgentType::Custom {
            String::new()
        } else {
            self.profile_mgr
                .default_for(self.launcher.agent)
                .map(|p| p.id)
                .unwrap_or_default()
        };
        self.launcher.open = true;
    }

    fn open_project_wizard(&mut self) {
        if self.quit_confirm_open {
            return;
        }
        self.close_non_quit_modals();
        let cur = self.active_cwd();
        let p = Path::new(&cur);
        let resolved = if p == Path::new(".") {
            std::env::current_dir().unwrap_or_else(|_| p.to_path_buf())
        } else {
            p.to_path_buf()
        };
        let parent = resolved
            .parent()
            .filter(|par| !par.as_os_str().is_empty())
            .unwrap_or(&resolved)
            .to_string_lossy()
            .to_string();
        self.wizard_state = NewProjectWizardState {
            path: parent,
            ..Default::default()
        };
        self.wizard_open = true;
    }

    fn open_existing_folder(&mut self) {
        let cur = self.active_cwd();
        let mut dlg = rfd::FileDialog::new();
        if Path::new(&cur).is_dir() {
            dlg = dlg.set_directory(&cur);
        }
        if let Some(picked) = dlg.pick_folder() {
            let path_str = picked.to_string_lossy().to_string();
            if let Some(existing) = self.project_mgr.find_by_path(&path_str) {
                self.select_project(existing);
            } else {
                let folder_name = picked
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "Project".to_string());
                self.project_mgr
                    .register(Some(&folder_name), &path_str, AgentType::Agy, Vec::new());
                let ws_id = self.ws_mgr.create_workspace(Some(&folder_name));
                self.drag_state = DragSnapState::default();
                self.renaming_ws = None;
                self.mode = WorkspaceMode::Code;
                self.spawn_pane_in_workspace(
                    Some(&ws_id),
                    AgentType::Agy,
                    None,
                    &path_str,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                );
                self.session_dirty = true;
            }
        }
    }

    fn select_project(&mut self, proj: Project) {
        if !Path::new(&proj.path).is_dir() {
            self.show_toast(
                format!("Project folder not found on disk: {}", proj.path),
                true,
            );
            return;
        }
        self.project_mgr.register(
            Some(&proj.name),
            &proj.path,
            proj.default_agent,
            proj.active_skills.clone(),
        );
        let target_norm = normalize_key(&proj.path);
        let existing_ws_id = self
            .ws_mgr
            .workspaces
            .iter()
            .find(|ws| {
                ws.panes
                    .values()
                    .any(|p| normalize_key(&p.cwd) == target_norm)
            })
            .map(|ws| ws.id.clone());

        if let Some(ws_id) = existing_ws_id {
            if self.ws_mgr.active_workspace_id != ws_id {
                self.drag_state = DragSnapState::default();
                self.renaming_ws = None;
            }
            self.ws_mgr.switch_workspace(&ws_id);
        } else {
            let ws_id = self.ws_mgr.create_workspace(Some(&proj.name));
            self.drag_state = DragSnapState::default();
            self.renaming_ws = None;
            let prof_sel = match proj.default_profile_id {
                Some(pid) => ProfileSelection::Explicit(Some(pid)),
                None => ProfileSelection::AutoDefault,
            };
            let policy = self.task_mgr.settings.default_policy;
            self.spawn_pane_with_selection(
                Some(&ws_id),
                None,
                proj.default_agent,
                prof_sel,
                &proj.path,
                None,
                Vec::new(),
                SplitDirection::Horizontal,
                policy,
                None,
                None,
                false,
            );
        }
        self.mode = WorkspaceMode::Code;
        self.fallback_cwd = proj.path;
        self.session_dirty = true;
    }

    fn handle_wizard_completed(&mut self, cfg: NewProjectWizardState) {
        let mut active_agents: Vec<AgentType> = Vec::new();
        for ag in AgentType::ALL_AGENTS {
            if cfg.agent_windows.get(&ag).copied().unwrap_or(0) > 0 {
                active_agents.push(ag);
            }
        }
        if active_agents.is_empty() {
            active_agents.push(AgentType::Agy);
        }

        let attached: Vec<_> = self
            .vault_mgr
            .list_prompts()
            .into_iter()
            .filter(|p| cfg.attached_prompt_ids.contains(&p.id))
            .collect();

        match self.skill_lib.scaffold_project(
            &cfg.path,
            &cfg.name,
            cfg.template,
            &cfg.skills,
            &active_agents,
            &attached,
        ) {
            Ok(project_path) => {
                let default_agent = active_agents[0];
                self.project_mgr.register(
                    Some(&cfg.name),
                    &project_path,
                    default_agent,
                    cfg.skills.clone(),
                );
                let ws_id = self.ws_mgr.create_workspace(Some(&cfg.name));
                self.drag_state = DragSnapState::default();
                self.renaming_ws = None;
                self.mode = WorkspaceMode::Code;

                let mut spawned_any = false;
                for ag in AgentType::ALL_AGENTS {
                    let count = cfg.agent_windows.get(&ag).copied().unwrap_or(0);
                    for idx in 0..count {
                        let dir = if !spawned_any || idx % 2 == 0 {
                            SplitDirection::Horizontal
                        } else {
                            SplitDirection::Vertical
                        };
                        self.spawn_pane_in_workspace(
                            Some(&ws_id),
                            ag,
                            None,
                            &project_path,
                            None,
                            Vec::new(),
                            dir,
                        );
                        spawned_any = true;
                    }
                }
                if !spawned_any {
                    self.spawn_pane_in_workspace(
                        Some(&ws_id),
                        AgentType::Agy,
                        None,
                        &project_path,
                        None,
                        Vec::new(),
                        SplitDirection::Horizontal,
                    );
                }
                self.ws_mgr.equalize_splits();
                self.session_dirty = true;

                self.show_toast(format!("Created & launched '{}'", cfg.name), false);
            }
            Err(e) => {
                self.wizard_open = true;
                self.wizard_state.error = Some(e);
            }
        }
    }

    fn execute_palette_cmd(
        &mut self,
        ctx: &Context,
        cmd: PaletteCommand,
        first_urgent: Option<(String, String)>,
    ) {
        let cwd = self.active_cwd();
        match cmd {
            PaletteCommand::QuickAgent(ag) => {
                self.mode = WorkspaceMode::Code;
                self.spawn_pane_in_workspace(
                    None,
                    ag,
                    None,
                    &cwd,
                    None,
                    Vec::new(),
                    SplitDirection::Horizontal,
                );
            }
            PaletteCommand::SwitchMode(m) => {
                self.mode = m;
                self.session_dirty = true;
            }
            PaletteCommand::LaunchSquad(sq) => self.launch_squad_preset(sq),
            PaletteCommand::JumpToUrgent => {
                if let Some((ws_id, pid)) = first_urgent {
                    self.jump_to_pane(&ws_id, &pid);
                } else {
                    self.show_toast("All agents healthy — none blocked", false);
                }
            }
            PaletteCommand::CycleTheme => self.cycle_theme(ctx),
            PaletteCommand::OpenLauncher => self.open_launcher(),
            PaletteCommand::NewProjectWizard => self.open_project_wizard(),
            PaletteCommand::OpenFolder => self.open_existing_folder(),
            PaletteCommand::ToggleSidebar => self.toggle_sidebar(),
            PaletteCommand::SplitRight => {
                self.mode = WorkspaceMode::Code;
                self.split_pane(None, SplitDirection::Horizontal);
            }
            PaletteCommand::SplitDown => {
                self.mode = WorkspaceMode::Code;
                self.split_pane(None, SplitDirection::Vertical);
            }
            PaletteCommand::ClosePane => {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.remove_pane_with_cleanup(ctx, &pid);
                }
            }
            PaletteCommand::ToggleMaximize => {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.ws_mgr.toggle_maximize(&pid);
                    self.session_dirty = true;
                }
            }
            PaletteCommand::ToggleFloat => {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.ws_mgr.toggle_floating(&pid);
                    self.session_dirty = true;
                }
            }
            PaletteCommand::EqualizeSplits => {
                self.ws_mgr.equalize_splits();
                self.session_dirty = true;
            }
            PaletteCommand::RotateLayout => {
                self.ws_mgr.rotate_layout();
                self.session_dirty = true;
            }
            PaletteCommand::NewWorkspace => {
                self.ws_mgr.create_workspace(None);
                self.drag_state = DragSnapState::default();
                self.renaming_ws = None;
                self.mode = WorkspaceMode::Code;
                self.session_dirty = true;
            }
            PaletteCommand::ToggleGit => self.toggle_git_drawer(),
            PaletteCommand::ToggleScratchpad => {
                self.is_scratchpad_open = !self.is_scratchpad_open;
            }
            PaletteCommand::ToggleSkills => self.toggle_skills_modal(),
            PaletteCommand::ToggleProfiles => self.toggle_profiles_modal(),
            PaletteCommand::OpenBroadcast => self.open_broadcast_modal(),
            PaletteCommand::OpenAuditLog => self.toggle_audit_modal(),
            PaletteCommand::OpenShortcuts => self.toggle_shortcuts_modal(),
            PaletteCommand::OpenSettings => self.toggle_settings_modal(),
        }
    }

    fn handle_global_shortcuts(
        &mut self,
        ctx: &Context,
        first_urgent: Option<(String, String)>,
    ) {
        let open_pal = ctx.input_mut(|i| {
            i.consume_key(Modifiers::CTRL, Key::K)
                || i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::P)
                || i.consume_key(Modifiers::NONE, Key::F1)
        });
        if open_pal {
            self.open_command_palette();
            return;
        }

        // Allow modal toggle shortcuts to close their active topmost modal when open
        if !self.quit_confirm_open && !self.palette_ui.open {
            if self.audit_modal.open
                && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::A))
            {
                self.audit_modal.open = false;
                return;
            }
            if !self.audit_modal.open
                && !self.handoff_modal.open
                && !self.template_preview.as_ref().is_some_and(|t| t.open)
            {
                if self.shortcuts_open
                    && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Slash))
                {
                    self.shortcuts_open = false;
                    return;
                }
                if self.broadcast_modal.open
                    && !self.shortcuts_open
                    && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::B))
                {
                    self.broadcast_modal.open = false;
                    return;
                }
                if self.profiles_modal.open
                    && !self.shortcuts_open
                    && !self.broadcast_modal.open
                    && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::P))
                {
                    self.profiles_modal.open = false;
                    self.profiles_modal.confirm_delete_id = None;
                    return;
                }
                if self.skill_modal.open
                    && !self.shortcuts_open
                    && !self.broadcast_modal.open
                    && !self.profiles_modal.open
                    && ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::S))
                {
                    self.skill_modal.open = false;
                    self.skill_modal.confirm_delete_skill = None;
                    return;
                }
            }
        }

        if self.any_modal_open() {
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Num1)) {
            self.mode = WorkspaceMode::Code;
            self.session_dirty = true;
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Num2)) {
            self.mode = WorkspaceMode::Board;
            self.session_dirty = true;
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Num3)) {
            self.mode = WorkspaceMode::Thread;
            self.session_dirty = true;
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F6)) {
            self.cycle_landmark_region(ctx, true);
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6)) {
            self.cycle_landmark_region(ctx, false);
            return;
        }

        if self.non_terminal_widget_focused(ctx) {
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
            self.open_existing_folder();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::B)) {
            self.open_broadcast_modal();
            return;
        }
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::CTRL, Key::B) || i.consume_key(Modifiers::ALT, Key::B)
        }) {
            self.toggle_sidebar();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Slash)) {
            self.toggle_shortcuts_modal();
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::U)) {
            if let Some((ws_id, pid)) = first_urgent {
                self.jump_to_pane(&ws_id, &pid);
            }
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::T)) {
            self.cycle_theme(ctx);
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::A)) {
            self.toggle_audit_modal();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::N)) {
            self.open_launcher();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::O)) {
            self.open_project_wizard();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::G)) {
            self.toggle_git_drawer();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::S)) {
            self.toggle_skills_modal();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::P)) {
            self.toggle_profiles_modal();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::C)) {
            self.is_scratchpad_open = !self.is_scratchpad_open;
            return;
        }

        if self.mode == WorkspaceMode::Code {
            let alt_shift = Modifiers::ALT | Modifiers::SHIFT;
            let alt_ctrl = Modifiers::ALT | Modifiers::CTRL;
            if ctx.input_mut(|i| i.consume_key(alt_ctrl, Key::ArrowLeft)) {
                self.ws_mgr.resize_active_split(CardinalDir::Left, 0.05);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_ctrl, Key::ArrowRight)) {
                self.ws_mgr.resize_active_split(CardinalDir::Right, 0.05);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_ctrl, Key::ArrowUp)) {
                self.ws_mgr.resize_active_split(CardinalDir::Up, 0.05);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_ctrl, Key::ArrowDown)) {
                self.ws_mgr.resize_active_split(CardinalDir::Down, 0.05);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::H)) {
                self.split_pane(None, SplitDirection::Horizontal);
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::V)) {
                self.split_pane(None, SplitDirection::Vertical);
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::ArrowLeft)) {
                self.ws_mgr.swap_active_dir(CardinalDir::Left);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::ArrowRight)) {
                self.ws_mgr.swap_active_dir(CardinalDir::Right);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::ArrowUp)) {
                self.ws_mgr.swap_active_dir(CardinalDir::Up);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::ArrowDown)) {
                self.ws_mgr.swap_active_dir(CardinalDir::Down);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::E)) {
                self.ws_mgr.equalize_splits();
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::R)) {
                self.ws_mgr.rotate_layout();
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F)) {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.ws_mgr.toggle_floating(&pid);
                    self.session_dirty = true;
                }
                return;
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::M)) {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.ws_mgr.toggle_maximize(&pid);
                    self.session_dirty = true;
                }
                return;
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::W)) {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.remove_pane_with_cleanup(ctx, &pid);
                }
                return;
            } else if ctx.input_mut(|i| {
                i.consume_key(Modifiers::ALT, Key::L)
                    || i.consume_key(Modifiers::ALT, Key::ArrowRight)
            }) {
                self.ws_mgr.navigate_focus_dir(CardinalDir::Right);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| {
                i.consume_key(Modifiers::ALT, Key::H)
                    || i.consume_key(Modifiers::ALT, Key::ArrowLeft)
            }) {
                self.ws_mgr.navigate_focus_dir(CardinalDir::Left);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| {
                i.consume_key(Modifiers::ALT, Key::J)
                    || i.consume_key(Modifiers::ALT, Key::ArrowDown)
            }) {
                self.ws_mgr.navigate_focus_dir(CardinalDir::Down);
                self.session_dirty = true;
                return;
            } else if ctx.input_mut(|i| {
                i.consume_key(Modifiers::ALT, Key::K)
                    || i.consume_key(Modifiers::ALT, Key::ArrowUp)
            }) {
                self.ws_mgr.navigate_focus_dir(CardinalDir::Up);
                self.session_dirty = true;
                return;
            }
        }

        let num_keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (idx, k) in num_keys.into_iter().enumerate() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, k)) {
                if idx < self.ws_mgr.workspaces.len() {
                    self.ws_mgr.switch_by_index(idx);
                    self.drag_state = DragSnapState::default();
                    self.renaming_ws = None;
                    self.session_dirty = true;
                }
                break;
            }
        }
    }

    pub fn render_ui_frame(&mut self, ctx: &Context) {
        self.landmark_cycled_this_frame = false;
        let p = palette();
        // Opaque theme base under everything: the GL surface has an alpha channel (for the floating
        // bubble), so any pixel panels leave unpainted would otherwise show the desktop through.
        ctx.layer_painter(egui::LayerId::background()).rect_filled(
            ctx.screen_rect(),
            CornerRadius::ZERO,
            p.bg_base,
        );
        self.sync_attention(ctx);

        // Mark all live sessions hidden by default; visible rendered panes set true later in this frame
        for ws in &self.ws_mgr.workspaces {
            for pane in ws.panes.values() {
                if !pane.session_id.is_empty() {
                    if let Some(sess) = self.pty_mgr.get(&pane.session_id) {
                        sess.set_visible(false);
                    }
                }
            }
        }

        // Poll completed background Git Worktree provisioning jobs & staggered wake queue
        self.poll_native_discovery(ctx);
        self.process_wake_queue(ctx);
        self.poll_native_discovery(ctx);
        let mut completed_jobs = Vec::new();
        let mut pending_jobs = Vec::new();
        for job_entry in std::mem::take(&mut self.worktree_jobs) {
            match job_entry.rx.try_recv() {
                Ok(job) => completed_jobs.push(job),
                Err(TryRecvError::Empty) => pending_jobs.push(job_entry),
                Err(TryRecvError::Disconnected) => {
                    if let Some(tid) = job_entry.task_id {
                        self.board_ui.dispatching_ids.remove(&tid);
                    }
                    self.show_toast("Worktree provisioning thread terminated unexpectedly", true);
                }
            }
        }
        self.worktree_jobs = pending_jobs;

        for job in completed_jobs {
            if let Some(ref task) = job.kanban_task {
                self.board_ui.dispatching_ids.remove(&task.id);
            }
            if !self.ws_mgr.has_workspace(&job.ws_id) {
                self.show_toast(
                    "Target workspace was closed during worktree provisioning — cancelled spawn",
                    true,
                );
                continue;
            }
            let mut worktree_skipped = false;
            let (target_cwd, wt_branch) = match job.outcome {
                Ok((wt_path, br)) => {
                    self.audit_logger.log(
                        AuditEventKind::WorktreeOp,
                        job.agent.display_name(),
                        &wt_path,
                        RiskLevel::Low,
                        job.policy,
                        format!("Provisioned worktree {br}"),
                    );
                    (wt_path, Some(br))
                }
                Err(e) => {
                    worktree_skipped = true;
                    self.show_toast(
                        format!("Worktree skipped ({e}) — using active directory"),
                        true,
                    );
                    (job.base_cwd.clone(), None)
                }
            };
            if let Some(task) = job.kanban_task {
                self.finish_kanban_spawn(
                    job.ws_id,
                    task,
                    &job.base_cwd,
                    target_cwd,
                    wt_branch,
                    worktree_skipped,
                );
            } else {
                self.mode = WorkspaceMode::Code;
                if let Some((pane_id, session_id, is_fb)) = self.spawn_pane_with_selection(
                    Some(&job.ws_id),
                    None,
                    job.agent,
                    job.profile_sel,
                    &target_cwd,
                    wt_branch,
                    job.args,
                    job.split_dir,
                    job.policy,
                    job.base_branch,
                    job.custom_name,
                    worktree_skipped,
                ) {
                    if let Some(brief_text) = job.pending_brief_text {
                        if job.agent == AgentType::Custom || is_fb {
                            self.append_brief_to_scratchpad(&brief_text, is_fb);
                        } else {
                            let now = Instant::now();
                            self.pending_briefs.push(PendingBrief {
                                session_id,
                                pane_id,
                                brief: brief_text,
                                min_ready_at: now + Duration::from_millis(1200),
                                deadline_at: now + Duration::from_secs(7),
                            });
                        }
                    }
                }
            }
        }

        // Dispatch queued Kanban / Handoff briefs safely once the target CLI agent finishes initializing
        let now = Instant::now();
        let queued = std::mem::take(&mut self.pending_briefs);
        let mut remaining = Vec::new();
        for pb in queued {
            let Some(sess) = self.pty_mgr.get(&pb.session_id) else {
                self.task_mgr.clear_links_for_pane(&pb.pane_id);
                self.show_toast(
                    "Agent pane closed before Kanban brief was delivered",
                    true,
                );
                continue;
            };
            if sess.is_exited().is_some() {
                self.task_mgr.clear_links_for_pane(&pb.pane_id);
                self.show_toast(
                    "Agent session exited before Kanban brief was delivered",
                    true,
                );
                continue;
            }
            // SECURITY GUARD: Never execute natural-language briefs as shell commands in Custom or fallback shells!
            if sess.agent == AgentType::Custom || sess.is_fallback_shell {
                self.append_brief_to_scratchpad(&pb.brief, sess.is_fallback_shell);
                continue;
            }
            if now >= pb.min_ready_at && (sess.is_ready_for_brief() || now >= pb.deadline_at) {
                let pane_opt = self.find_pane_across_workspaces(&pb.pane_id);
                self.dispatch_text_to_session(
                    &sess,
                    pane_opt.as_ref(),
                    &pb.brief,
                    true,
                    false,
                    AuditEventKind::PromptDispatch,
                );
            } else {
                ctx.request_repaint_after(Duration::from_millis(220));
                remaining.push(pb);
            }
        }
        self.pending_briefs = remaining;

        // Collect Herdr Live Fleet Rollup across all workspaces
        let terminal_visible = self.is_terminal_visible();
        let mut fleet_entries = collect_fleet_entries(
            &self.ws_mgr.workspaces,
            &self.ws_mgr.active_workspace_id,
            terminal_visible,
            &self.pty_mgr,
        );
        for entry in &mut fleet_entries {
            if let Some(cwd_key) = self
                .ws_mgr
                .workspaces
                .iter()
                .find(|w| w.id == entry.ws_id)
                .and_then(|w| w.panes.get(&entry.pane_id))
                .map(|pn| normalize_key(&pn.cwd))
            {
                entry.collision_count = self
                    .collision_report
                    .collisions_by_cwd
                    .get(&cwd_key)
                    .map(|v| v.len())
                    .unwrap_or(0);
            }
        }
        let dormant_count: usize = self
            .ws_mgr
            .workspaces
            .iter()
            .flat_map(|ws| ws.panes.values())
            .filter(|pn| matches!(pn.lifecycle, PaneLifecycle::Dormant { .. }))
            .count();
        let total_cost_usd: f64 = fleet_entries
            .iter()
            .filter_map(|e| e.telemetry.estimated_cost_usd)
            .sum();
        let total_turns: u32 = fleet_entries
            .iter()
            .map(|e| e.telemetry.turn_count)
            .sum();
        let unique_collision_files: BTreeSet<&str> = self
            .collision_report
            .collisions_by_cwd
            .values()
            .flat_map(|list| list.iter().map(|c| c.rel_path.as_str()))
            .collect();
        let fleet_summary = FleetSummary {
            working_count: fleet_entries
                .iter()
                .filter(|e| e.state == AgentActivityState::Working)
                .count(),
            needs_you_count: fleet_entries
                .iter()
                .filter(|e| e.state == AgentActivityState::NeedsYou)
                .count(),
            done_count: fleet_entries
                .iter()
                .filter(|e| e.state == AgentActivityState::Done)
                .count(),
            total_cost_usd,
            total_turns,
            collision_count: unique_collision_files.len(),
            dormant_count,
            first_urgent: fleet_entries
                .iter()
                .find(|e| e.state == AgentActivityState::NeedsYou)
                .map(|e| (e.ws_id.clone(), e.pane_id.clone())),
            first_working: fleet_entries
                .iter()
                .find(|e| e.state == AgentActivityState::Working)
                .map(|e| (e.ws_id.clone(), e.pane_id.clone())),
            first_done: fleet_entries
                .iter()
                .find(|e| e.state == AgentActivityState::Done)
                .map(|e| (e.ws_id.clone(), e.pane_id.clone())),
        };

        let busy_agents = fleet_summary.working_count + fleet_summary.needs_you_count;
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_immediate_quit
            && busy_agents > 0
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_confirm_open = true;
        }

        self.handle_global_shortcuts(ctx, fleet_summary.first_urgent.clone());

        // Periodic / CWD-driven non-blocking Git status sync + Fleet Collision Radar
        let cur_cwd = self.active_cwd();
        let cwd_changed = normalize_key(&cur_cwd) != normalize_key(&self.last_git_cwd);
        if cwd_changed {
            self.last_git_cwd = cur_cwd.clone();
            self.last_git_poll = Instant::now();
            self.git_status = GitStatus::default();
            self.git_commits.clear();
            self.git_branches.clear();
            self.git_ui.worktrees.clear();
            self.git_ui.confirm_push = false;
            self.git_ui.confirm_discard_path = None;
            self.git_ui.confirm_remove_worktree = None;
            self.git_ui.confirm_merge_worktree = None;
            self.git_ui.pr_composer = None;
            self.git_ui.remove_wt_delete_branch = false;
            self.git_ui.commit_message.clear();
            self.git_ui.scoped_cwd = cur_cwd.clone();
            self.git_worker
                .send(GitRequest::Refresh { cwd: cur_cwd.clone() });
            if self.is_git_open || self.git_ui.active_tab == 1 {
                self.git_worker.send(GitRequest::RefreshWorktrees {
                    cwd: cur_cwd.clone(),
                });
            }
        } else if self.last_git_poll.elapsed() > Duration::from_secs(4) {
            self.last_git_poll = Instant::now();
            self.git_worker
                .send(GitRequest::Refresh { cwd: cur_cwd.clone() });
        }

        let fleet_cwds: Vec<String> = self
            .ws_mgr
            .workspaces
            .iter()
            .flat_map(|ws| ws.panes.values().map(|pn| pn.cwd.clone()))
            .filter(|c| !c.trim().is_empty())
            .collect();
        if fleet_cwds.is_empty() {
            if !self.collision_report.collisions_by_cwd.is_empty()
                || !self.collision_report.shared_cwds.is_empty()
            {
                self.collision_report = CollisionReport::default();
                self.git_ui.collisions = CollisionReport::default();
            }
        } else if cwd_changed || self.last_collision_poll.elapsed() > Duration::from_secs(4) {
            self.last_collision_poll = Instant::now();
            self.git_worker
                .send(GitRequest::ScanFleetCollisions { cwds: fleet_cwds });
        }

        for ev in self.git_worker.poll() {
            match ev {
                GitEvent::Snapshot {
                    cwd,
                    status,
                    commits,
                    branches,
                } => {
                    if normalize_key(&cwd) == normalize_key(&cur_cwd) {
                        self.git_status = status;
                        self.git_commits = commits;
                        self.git_branches = branches;
                    }
                }
                GitEvent::Worktrees { cwd, worktrees } => {
                    if normalize_key(&cwd) == normalize_key(&cur_cwd) {
                        self.git_ui.worktrees = worktrees;
                    }
                }
                GitEvent::DiffLoaded {
                    cwd,
                    title,
                    file_path,
                    diff,
                    staged,
                } => {
                    self.git_ui.diff_confirm_discard = false;
                    self.git_ui.diff_modal =
                        Some(DiffModalState::from_diff(cwd, title, file_path, diff, staged));
                }
                GitEvent::CommitSucceeded { cwd } => {
                    if normalize_key(&cwd) == normalize_key(&cur_cwd) {
                        self.git_ui.commit_message.clear();
                    }
                }
                GitEvent::Notice { message, is_error } => {
                    self.show_toast(message, is_error);
                }
                GitEvent::WorktreeSafetyReport {
                    id,
                    wt_path,
                    branch,
                    dirty_count,
                    unmerged_commits,
                } => {
                    if self.pending_shipped_safety_task_id.as_deref() == Some(id.as_str()) {
                        self.pending_shipped_safety_task_id = None;
                        self.shipped_cleanup_confirm = Some(ShippedWorktreeCleanup {
                            task_id: id,
                            repo_cwd: cur_cwd.clone(),
                            wt_path,
                            branch,
                            dirty_count,
                            unmerged_commits,
                        });
                    }
                }
                GitEvent::CollisionsUpdated(report) => {
                    self.collision_report = report.clone();
                    self.git_ui.collisions = report;
                }
            }
        }

        let is_win_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        handle_frameless_resize_edges(ctx, is_win_maximized);

        // Unified Custom Apple-Grade Header Bar
        let skills_cnt = self.skill_lib.list_installed().len();
        let prof_cnt = self.profile_mgr.list(None).len();
        let mut hdr_action = HeaderAction::None;
        egui::TopBottomPanel::top("aqro_top_header")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                hdr_action = render_header(
                    ui,
                    &cur_cwd,
                    self.mode,
                    self.theme,
                    &fleet_summary,
                    &self.git_status,
                    skills_cnt,
                    prof_cnt,
                    self.is_git_open,
                    self.is_scratchpad_open,
                    self.skill_modal.open,
                    self.profiles_modal.open,
                    is_win_maximized,
                );
            });

        match hdr_action {
            HeaderAction::None => {}
            HeaderAction::ToggleSidebar => self.toggle_sidebar(),
            HeaderAction::SetMode(m) => {
                if self.mode != m {
                    self.mode = m;
                    self.session_dirty = true;
                }
            }
            HeaderAction::OpenNewProject => self.open_project_wizard(),
            HeaderAction::OpenExistingFolder => self.open_existing_folder(),
            HeaderAction::OpenCommandPalette => self.open_command_palette(),
            HeaderAction::OpenLauncher => self.open_launcher(),
            HeaderAction::JumpToPane { ws_id, pane_id } => self.jump_to_pane(&ws_id, &pane_id),
            HeaderAction::ToggleGit => self.toggle_git_drawer(),
            HeaderAction::ShowCollisions => {
                self.is_git_open = true;
                self.git_ui.active_tab = 1;
                let cwd = self.active_cwd();
                self.git_worker.send(GitRequest::Refresh { cwd: cwd.clone() });
                self.git_worker.send(GitRequest::RefreshWorktrees { cwd });
            }
            HeaderAction::EqualizeSplits => {
                self.ws_mgr.equalize_splits();
                self.session_dirty = true;
            }
            HeaderAction::RotateLayout => {
                self.ws_mgr.rotate_layout();
                self.session_dirty = true;
            }
            HeaderAction::OpenBroadcast => self.open_broadcast_modal(),
            HeaderAction::ToggleScratchpad => {
                self.is_scratchpad_open = !self.is_scratchpad_open;
            }
            HeaderAction::ToggleSkills => self.toggle_skills_modal(),
            HeaderAction::ToggleProfiles => self.toggle_profiles_modal(),
            HeaderAction::ToggleAuditLog => self.toggle_audit_modal(),
            HeaderAction::CycleTheme => self.cycle_theme(ctx),
            HeaderAction::OpenShortcuts => self.toggle_shortcuts_modal(),
            HeaderAction::OpenSettings => self.toggle_settings_modal(),
            HeaderAction::WindowMinimize => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            HeaderAction::WindowToggleMaximize => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_win_maximized));
            }
            HeaderAction::WindowClose => {
                if busy_agents > 0 && !self.allow_immediate_quit {
                    self.quit_confirm_open = true;
                } else {
                    self.allow_immediate_quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Smooth Animated Left Fleet & Spaces Sidebar
        let target_sb_w = if self.sidebar_collapsed { 48.0 } else { 246.0 };
        let anim_sb_w = ctx.animate_value_with_time(
            egui::Id::new("sidebar_width_spring"),
            target_sb_w,
            0.16,
        );
        let projects = self.project_mgr.list();
        let mut sb_action = SidebarAction::None;
        egui::SidePanel::left("aqro_left_sidebar")
            .resizable(false)
            .exact_width(anim_sb_w)
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                sb_action = render_project_sidebar(
                    ui,
                    &projects,
                    &fleet_entries,
                    &cur_cwd,
                    anim_sb_w < 110.0,
                    &mut self.sidebar_filter,
                );
            });

        match sb_action {
            SidebarAction::None => {}
            SidebarAction::ToggleCollapse => self.toggle_sidebar(),
            SidebarAction::JumpToAgent { ws_id, pane_id } => self.jump_to_pane(&ws_id, &pane_id),
            SidebarAction::SelectProject(pr) => self.select_project(pr),
            SidebarAction::OpenNewProject => self.open_project_wizard(),
            SidebarAction::OpenFolder => self.open_existing_folder(),
            SidebarAction::RevealInExplorer(path) => {
                if let Err(e) = ProjectManager::reveal_in_explorer(&path) {
                    self.show_toast(e, true);
                }
            }
            SidebarAction::DeleteProject(id) => {
                self.project_mgr.remove(&id);
            }
        }

        // Right Scratchpad & Prompt Vault Drawer
        if self.is_scratchpad_open {
            let has_active = self
                .ws_mgr
                .active_pane()
                .and_then(|p| self.pty_mgr.get(&p.session_id))
                .is_some_and(|s| s.is_exited().is_none());
            let mut sc_act = ScratchpadAction::None;
            egui::SidePanel::right("aqro_scratchpad_drawer")
                .resizable(true)
                .default_width(350.0)
                .min_width(260.0)
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    sc_act = render_scratchpad_drawer(
                        ui,
                        &mut self.vault_mgr,
                        &mut self.scratchpad_ui,
                        has_active,
                    );
                });
            match sc_act {
                ScratchpadAction::None => {}
                ScratchpadAction::Close => self.is_scratchpad_open = false,
                ScratchpadAction::SendToActiveTerminal { text, submit_enter } => {
                    if let Some(pane) = self.ws_mgr.active_pane().cloned() {
                        if let Some(sess) = self.pty_mgr.get(&pane.session_id) {
                            if self.dispatch_text_to_session(
                                &sess,
                                Some(&pane),
                                &text,
                                submit_enter,
                                true,
                                AuditEventKind::PromptDispatch,
                            ) {
                                let verb = if submit_enter {
                                    "Submitted prompt to active terminal"
                                } else {
                                    "Pasted prompt into active terminal"
                                };
                                self.show_toast(verb, false);
                            }
                        }
                    }
                }
                ScratchpadAction::OpenTemplatePreview {
                    title,
                    template,
                    submit_enter,
                } => {
                    self.close_non_quit_modals();
                    self.template_preview = Some(TemplatePreviewState {
                        open: true,
                        title,
                        template,
                        submit_enter,
                        inputs: HashMap::new(),
                    });
                }
                ScratchpadAction::Toast(msg, is_err) => self.show_toast(msg, is_err),
            }
        }

        // Right Git Source Control Drawer
        if self.is_git_open {
            let mut git_act = GitDrawerAction::None;
            egui::SidePanel::right("aqro_git_drawer")
                .resizable(true)
                .default_width(310.0)
                .min_width(250.0)
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    git_act = render_git_drawer(
                        ui,
                        &cur_cwd,
                        &self.git_status,
                        &self.git_commits,
                        &self.git_branches,
                        &mut self.git_ui,
                    );
                });
            match git_act {
                GitDrawerAction::None => {}
                GitDrawerAction::Close => self.is_git_open = false,
                GitDrawerAction::Request(r) => self.dispatch_git_request(r),
                GitDrawerAction::FocusWorktree(wt_path) => {
                    let target_norm = normalize_key(&wt_path);
                    let active_ws_id = self.ws_mgr.active_workspace_id.clone();
                    let existing = self
                        .ws_mgr
                        .active()
                        .panes
                        .values()
                        .find(|p| normalize_key(&p.cwd) == target_norm)
                        .map(|p| (active_ws_id, p.id.clone()))
                        .or_else(|| {
                            self.ws_mgr.workspaces.iter().find_map(|ws| {
                                ws.panes
                                    .values()
                                    .find(|p| normalize_key(&p.cwd) == target_norm)
                                    .map(|p| (ws.id.clone(), p.id.clone()))
                            })
                        });
                    if let Some((ws_id, pane_id)) = existing {
                        self.jump_to_pane(&ws_id, &pane_id);
                        self.mode = WorkspaceMode::Code;
                        self.show_toast(format!("Focused worktree pane ({wt_path})"), false);
                    } else if !Path::new(&wt_path).is_dir() {
                        self.show_toast(
                            format!("Worktree path not found on disk: {wt_path}"),
                            true,
                        );
                    } else {
                        let wt_branch = self
                            .git_ui
                            .worktrees
                            .iter()
                            .find(|w| normalize_key(&w.path) == target_norm)
                            .map(|w| w.branch.clone())
                            .filter(|b| !b.is_empty() && b != "(detached)");
                        self.mode = WorkspaceMode::Code;
                        self.spawn_pane_in_workspace(
                            None,
                            AgentType::Custom,
                            None,
                            &wt_path,
                            wt_branch,
                            Vec::new(),
                            SplitDirection::Horizontal,
                        );
                    }
                }
                GitDrawerAction::Toast(msg, is_err) => self.show_toast(msg, is_err),
            }
        }

        // Workspace Tab Strip
        let ws_bar_terminal_visible = self.is_terminal_visible();
        let mut ws_action = WorkspaceBarAction::None;
        egui::TopBottomPanel::top("aqro_workspace_bar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                ws_action = render_workspace_bar(
                    ui,
                    &self.ws_mgr.workspaces,
                    &self.ws_mgr.active_workspace_id,
                    ws_bar_terminal_visible,
                    &self.pty_mgr,
                    &mut self.renaming_ws,
                );
            });

        match ws_action {
            WorkspaceBarAction::None => {}
            WorkspaceBarAction::Switch(id) => {
                if self.ws_mgr.active_workspace_id != id {
                    self.drag_state = DragSnapState::default();
                    self.renaming_ws = None;
                    self.session_dirty = true;
                }
                self.ws_mgr.switch_workspace(&id);
            }
            WorkspaceBarAction::New => {
                self.ws_mgr.create_workspace(None);
                self.drag_state = DragSnapState::default();
                self.renaming_ws = None;
                self.session_dirty = true;
            }
            WorkspaceBarAction::Delete(id) => {
                self.delete_workspace_with_cleanup(ctx, &id);
            }
            WorkspaceBarAction::StartRename(id, cur) => {
                self.renaming_ws = Some((id, cur));
            }
            WorkspaceBarAction::CommitRename(id, name) => {
                self.ws_mgr.rename_workspace(&id, &name);
                self.renaming_ws = None;
                self.session_dirty = true;
            }
            WorkspaceBarAction::CancelRename => {
                self.renaming_ws = None;
            }
            WorkspaceBarAction::WakeAllDormant => {
                let mut dormant_ids: Vec<String> = self
                    .ws_mgr
                    .workspaces
                    .iter()
                    .flat_map(|ws| {
                        ws.panes
                            .values()
                            .filter(|pn| matches!(pn.lifecycle, PaneLifecycle::Dormant { .. }))
                            .map(|pn| pn.id.clone())
                    })
                    .collect();
                dormant_ids.sort();
                let count = dormant_ids.len();
                if count > 0 {
                    self.enqueue_staggered_wakes(dormant_ids, WakeStrategy::Resume);
                    self.next_wake_at = None;
                    self.process_wake_queue(ctx);
                    if self.wake_queue.is_empty() {
                        self.show_toast(format!("Woke {count} dormant session(s)"), false);
                    } else {
                        self.show_toast(
                            format!("Resuming {count} dormant session(s)..."),
                            false,
                        );
                    }
                }
            }
        }

        // Synchronize keyboard focus to the active terminal canvas when switching panes/workspaces
        // programmatically in Code mode (must run before render_tiling_grid to avoid 1-frame deadlock).
        self.sync_terminal_focus(ctx, false);

        let agent_list = self.agent_detector.list();

        // Central Mode Canvas: Code | Board | Thread
        let ws_snapshot = self.ws_mgr.active().clone();
        match self.mode {
            WorkspaceMode::Code => {
                let non_term_focus = ctx
                    .memory(|m| m.focused())
                    .is_some_and(|fid| !self.is_any_terminal_canvas_id(fid));
                let capture_terminal_keys = !self.any_modal_open()
                    && !non_term_focus
                    && !(self.landmark_cycled_this_frame && self.landmark_focus_idx != 2);
                let mut grid_act = GridAction::None;
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        grid_act = render_tiling_grid(
                            ui,
                            &ws_snapshot,
                            &self.pty_mgr,
                            &agent_list,
                            capture_terminal_keys,
                            &mut self.pane_ui,
                            &mut self.drag_state,
                        );
                    });

                self.ws_mgr.last_pane_rects = self.drag_state.last_pane_rects.clone();

                match grid_act {
                    GridAction::None => {}
                    GridAction::FocusPane(pid) => {
                        self.ws_mgr.focus_pane(&pid);
                        self.landmark_focus_idx = 2;
                        self.session_dirty = true;
                    }
                    GridAction::ClosePane(pid) => self.remove_pane_with_cleanup(ctx, &pid),
                    GridAction::SplitPane(pid, dir) => self.split_pane(Some(&pid), dir),
                    GridAction::ResizeSplit(sid, ratio) => {
                        self.ws_mgr.resize_split(&sid, ratio);
                        self.session_dirty = true;
                    }
                    GridAction::ToggleMaximize(pid) => {
                        self.ws_mgr.toggle_maximize(&pid);
                        self.session_dirty = true;
                    }
                    GridAction::ToggleFloat(pid) => {
                        self.ws_mgr.toggle_floating(&pid);
                        self.session_dirty = true;
                    }
                    GridAction::UpdateFloatRect(pid, r) => {
                        if let Some(pn) = self.ws_mgr.active_mut().panes.get_mut(&pid) {
                            pn.floating_rect = r;
                            self.session_dirty = true;
                        }
                    }
                    GridAction::MovePane {
                        source_id,
                        target_id,
                        pos,
                    } => {
                        self.ws_mgr
                            .move_pane(&source_id, target_id.as_deref(), pos);
                        self.session_dirty = true;
                    }
                    GridAction::RestartPane(pid) => self.restart_pane(ctx, &pid),
                    GridAction::ZoomPane(pid, delta) => {
                        if let Some(pn) = self.ws_mgr.active_mut().panes.get_mut(&pid) {
                            pn.font_size = (pn.font_size + delta).clamp(9.0, 24.0);
                            self.session_dirty = true;
                        }
                    }
                    GridAction::QuickReply { session_id, bytes } => {
                        self.handle_quick_reply_bytes(&session_id, &bytes, false);
                    }
                    GridAction::WakePane { pane_id, strategy } => {
                        self.wake_pane(ctx, &pane_id, strategy, true);
                    }
                    GridAction::OpenRename(pid) => self.open_rename_for_pane(&pid),
                    GridAction::OpenHandoff(pid) => self.open_handoff_for_pane(&pid),
                    GridAction::OpenUrl(uri) => {
                        if let Err(e) = open_safe_external_url(&uri) {
                            self.show_toast(e, true);
                        }
                    }
                    GridAction::OpenFileLink {
                        path,
                        line,
                        col,
                        external,
                    } => {
                        self.open_file_link_target(&path, line, col, external);
                    }
                    GridAction::RequestRegionCycle { reverse } => {
                        self.cycle_landmark_region(ctx, reverse);
                    }
                    GridAction::QuickLaunch(ag) => {
                        self.spawn_pane_in_workspace(
                            None,
                            ag,
                            None,
                            &cur_cwd,
                            None,
                            Vec::new(),
                            SplitDirection::Horizontal,
                        );
                    }
                    GridAction::LaunchSquad(sq) => self.launch_squad_preset(sq),
                    GridAction::OpenLauncher => self.open_launcher(),
                    GridAction::OpenNewProject => self.open_project_wizard(),
                }
            }
            WorkspaceMode::Board => {
                let all_ws = self.ws_mgr.workspaces.clone();
                let mut b_act = BoardAction::None;
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        b_act = render_board_view(
                            ui,
                            &mut self.task_mgr,
                            &all_ws,
                            &self.pty_mgr,
                            &mut self.board_ui,
                        );
                    });
                match b_act {
                    BoardAction::None => {}
                    BoardAction::DispatchTask(task) => self.dispatch_kanban_task(ctx, task),
                    BoardAction::JumpToPane { ws_id, pane_id } => {
                        self.jump_to_pane(&ws_id, &pane_id);
                    }
                    BoardAction::MoveTask {
                        task_id,
                        new_status,
                        new_order,
                    } => {
                        let task_meta = self
                            .task_mgr
                            .tasks
                            .iter()
                            .find(|t| t.id == task_id)
                            .map(|t| {
                                (
                                    t.status,
                                    t.worktree_path.clone(),
                                    t.worktree_branch.clone(),
                                    t.base_branch.clone(),
                                    t.linked_pane_id.clone(),
                                )
                            });
                        self.task_mgr
                            .reorder_and_move(&task_id, new_status, new_order);
                        if new_status == KanbanStatus::Done {
                            if let Some((prev_status, Some(wt_path), wt_branch, base_branch, linked_pid)) =
                                task_meta
                            {
                                if prev_status != KanbanStatus::Done {
                                    let resolved_branch = wt_branch
                                        .or_else(|| {
                                            linked_pid
                                                .as_deref()
                                                .and_then(|pid| self.find_pane_across_workspaces(pid))
                                                .and_then(|pn| pn.worktree_branch)
                                        })
                                        .or_else(|| {
                                            let norm = normalize_key(&wt_path);
                                            self.git_ui
                                                .worktrees
                                                .iter()
                                                .find(|w| normalize_key(&w.path) == norm)
                                                .map(|w| w.branch.clone())
                                        })
                                        .unwrap_or_default();
                                    let resolved_base = base_branch
                                        .unwrap_or_else(|| self.git_ui.worktree_base_branch.clone());
                                    self.pending_shipped_safety_task_id = Some(task_id.clone());
                                    self.git_worker.send(GitRequest::InspectWorktreeSafety {
                                        id: task_id,
                                        wt_path,
                                        branch: resolved_branch,
                                        base_branch: resolved_base,
                                    });
                                }
                            }
                        }
                    }
                    BoardAction::OpenInThread { ws_id, pane_id } => {
                        self.jump_to_pane(&ws_id, &pane_id);
                        self.mode = WorkspaceMode::Thread;
                        self.session_dirty = true;
                    }
                    BoardAction::QuickReply { session_id, bytes } => {
                        self.handle_quick_reply_bytes(&session_id, &bytes, false);
                    }
                }
            }
            WorkspaceMode::Thread => {
                if !self.any_modal_open() {
                    if let Some(pn) = ws_snapshot
                        .active_pane_id
                        .as_deref()
                        .and_then(|pid| ws_snapshot.panes.get(pid))
                    {
                        if let Some(sess) = self.pty_mgr.get(&pn.session_id) {
                            sess.set_visible(true);
                        }
                    }
                }
                let mut t_act = ThreadAction::None;
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        t_act = render_thread_view(
                            ui,
                            &ws_snapshot,
                            &self.pty_mgr,
                            &mut self.thread_ui,
                        );
                    });
                match t_act {
                    ThreadAction::None => {}
                    ThreadAction::SwitchToCodeMode => {
                        self.mode = WorkspaceMode::Code;
                        self.session_dirty = true;
                    }
                    ThreadAction::FocusPane(pid) => {
                        self.ws_mgr.focus_pane(&pid);
                        self.session_dirty = true;
                    }
                    ThreadAction::SendRawBytes { session_id, bytes } => {
                        self.handle_quick_reply_bytes(&session_id, &bytes, false);
                    }
                    ThreadAction::PastePrompt {
                        session_id,
                        text,
                        submit_enter,
                    } => {
                        if let Some(sess) = self.pty_mgr.get(&session_id) {
                            let pane_opt = self.find_pane_by_session(&session_id);
                            self.dispatch_text_to_session(
                                &sess,
                                pane_opt.as_ref(),
                                &text,
                                submit_enter,
                                true,
                                AuditEventKind::PromptDispatch,
                            );
                        }
                    }
                    ThreadAction::SaveSnapshotToScratchpad(snap) => {
                        if !self.scratchpad_ui.scratchpad_text.is_empty() {
                            self.scratchpad_ui.scratchpad_text.push_str("\n\n---\n\n");
                        }
                        self.scratchpad_ui.scratchpad_text.push_str(&snap);
                        self.scratchpad_ui.tab_vault = false;
                        self.scratchpad_ui.dirty = false;
                        self.scratchpad_ui.last_edit_at = None;
                        self.is_scratchpad_open = true;
                        if let Err(e) = self
                            .vault_mgr
                            .try_save_scratchpad(&self.scratchpad_ui.scratchpad_text)
                        {
                            self.show_toast(
                                format!("Failed saving thread snapshot to Scratchpad: {e}"),
                                true,
                            );
                        } else {
                            self.show_toast("Saved thread snapshot to Scratchpad", false);
                        }
                    }
                    ThreadAction::OpenHandoff(pid) => self.open_handoff_for_pane(&pid),
                    ThreadAction::OpenLauncher => self.open_launcher(),
                    ThreadAction::Toast(msg, is_err) => self.show_toast(msg, is_err),
                }
            }
        }

        // Translucent backdrop scrim & reverse z-order topmost Escape handling across all modals:
        // QuitConfirm > Palette > AuditLog > Handoff > TemplatePreview > Shortcuts > Broadcast > Profiles > SkillLibrary > Wizard > Launcher > DiffModal
        if self.any_window_modal_open() {
            paint_modal_scrim(ctx);
            if !ctx.memory(|m| m.any_popup_open())
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                if self.quit_confirm_open {
                    self.quit_confirm_open = false;
                } else if self.rename_popup.open {
                    self.rename_popup.close();
                } else if self.settings_modal.open {
                    self.settings_modal.open = false;
                } else if self.resume_dialog.open {
                    self.resume_dialog.close();
                } else if self.palette_ui.open {
                    self.palette_ui.open = false;
                } else if self.audit_modal.open {
                    self.audit_modal.open = false;
                } else if self.handoff_modal.open {
                    self.handoff_modal.open = false;
                } else if self.template_preview.as_ref().is_some_and(|t| t.open) {
                    self.template_preview = None;
                } else if self.shortcuts_open {
                    self.shortcuts_open = false;
                } else if self.broadcast_modal.open {
                    self.broadcast_modal.open = false;
                } else if self.profiles_modal.open {
                    self.profiles_modal.open = false;
                    self.profiles_modal.confirm_delete_id = None;
                } else if self.skill_modal.open {
                    self.skill_modal.open = false;
                    self.skill_modal.confirm_delete_skill = None;
                } else if self.wizard_open {
                    self.wizard_open = false;
                } else if self.launcher.open {
                    self.launcher.open = false;
                } else if self.git_ui.diff_modal.is_some() {
                    if self.git_ui.diff_confirm_discard {
                        self.git_ui.diff_confirm_discard = false;
                    } else {
                        self.git_ui.diff_modal = None;
                    }
                } else if self.shipped_cleanup_confirm.is_some() {
                    self.shipped_cleanup_confirm = None;
                    self.pending_shipped_safety_task_id = None;
                }
            }
        }

        // Modals Layer (rendered bottom-to-top to match reverse Escape priority)
        if let Some(cleanup) = self.shipped_cleanup_confirm.clone() {
            let mut keep_open = true;
            let mut remove_now = false;
            egui::Window::new("Shipped Worktree Safety Check")
                .id(egui::Id::new("aqro_shipped_wt_cleanup_modal"))
                .open(&mut keep_open)
                .order(Order::Foreground)
                .collapsible(false)
                .resizable(false)
                .default_width(430.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let is_safe = cleanup.dirty_count == 0 && cleanup.unmerged_commits == 0;
                    if is_safe {
                        ui.label(
                            RichText::new("Linked worktree is clean and merged.")
                                .color(p.status_working)
                                .strong(),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "⚠ Warning: {} uncommitted change(s), {} unmerged commit(s)!",
                                cleanup.dirty_count, cleanup.unmerged_commits
                            ))
                            .color(p.status_error)
                            .strong(),
                        );
                    }
                    ui.label(
                        RichText::new(format!("Branch: {}", cleanup.branch))
                            .color(p.fg_secondary)
                            .monospace()
                            .small(),
                    );
                    ui.label(
                        RichText::new(&cleanup.wt_path)
                            .color(p.fg_muted)
                            .small(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Keep Worktree").clicked() {
                            self.shipped_cleanup_confirm = None;
                        }
                        let btn_lbl = if is_safe {
                            "Remove Worktree"
                        } else {
                            "Remove Worktree Anyway"
                        };
                        let rm_btn = egui::Button::new(
                            RichText::new(btn_lbl).color(p.status_error).strong(),
                        );
                        if ui.add(rm_btn).clicked() {
                            remove_now = true;
                        }
                    });
                });
            if remove_now {
                self.dispatch_git_request(GitRequest::RemoveWorktree {
                    cwd: cleanup.repo_cwd,
                    worktree_path: cleanup.wt_path,
                    delete_branch: None,
                });
                if let Some(t) = self
                    .task_mgr
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == cleanup.task_id)
                {
                    t.worktree_path = None;
                    t.worktree_branch = None;
                    self.task_mgr.save_tasks();
                }
                self.shipped_cleanup_confirm = None;
            } else if !keep_open {
                self.shipped_cleanup_confirm = None;
            }
        }

        match render_diff_modal(ctx, &cur_cwd, &mut self.git_ui) {
            DiffStudioAction::None => {}
            DiffStudioAction::Close => {
                self.git_ui.diff_modal = None;
                self.git_ui.diff_confirm_discard = false;
            }
            DiffStudioAction::Request(r) => self.dispatch_git_request(r),
            DiffStudioAction::ConfirmDiscardFile { cwd, path } => {
                self.git_worker.send(GitRequest::DiscardFile { cwd, path });
            }
            DiffStudioAction::SendReview { cwd, payload } => {
                let norm = normalize_key(&cwd);
                let target = self
                    .ws_mgr
                    .active_pane()
                    .and_then(|pn| {
                        let sess = self.pty_mgr.get(&pn.session_id)?;
                        if normalize_key(&pn.cwd) == norm
                            && pn.agent != AgentType::Custom
                            && !sess.is_fallback_shell
                            && sess.is_exited().is_none()
                        {
                            Some((pn.clone(), sess))
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        self.ws_mgr.active().panes.values().find_map(|pn| {
                            let sess = self.pty_mgr.get(&pn.session_id)?;
                            if normalize_key(&pn.cwd) == norm
                                && pn.agent != AgentType::Custom
                                && !sess.is_fallback_shell
                                && sess.is_exited().is_none()
                            {
                                Some((pn.clone(), sess))
                            } else {
                                None
                            }
                        })
                    })
                    .or_else(|| {
                        self.ws_mgr.workspaces.iter().find_map(|ws| {
                            ws.panes.values().find_map(|pn| {
                                let sess = self.pty_mgr.get(&pn.session_id)?;
                                if normalize_key(&pn.cwd) == norm
                                    && pn.agent != AgentType::Custom
                                    && !sess.is_fallback_shell
                                    && sess.is_exited().is_none()
                                {
                                    Some((pn.clone(), sess))
                                } else {
                                    None
                                }
                            })
                        })
                    })
                    .or_else(|| {
                        self.ws_mgr.active_pane().and_then(|pn| {
                            let sess = self.pty_mgr.get(&pn.session_id)?;
                            if pn.agent != AgentType::Custom
                                && !sess.is_fallback_shell
                                && sess.is_exited().is_none()
                            {
                                Some((pn.clone(), sess))
                            } else {
                                None
                            }
                        })
                    });

                if let Some((pane, sess)) = target {
                    if self.dispatch_text_to_session(
                        &sess,
                        Some(&pane),
                        &payload,
                        true,
                        false,
                        AuditEventKind::PromptDispatch,
                    ) {
                        self.git_ui.diff_modal = None;
                        self.git_ui.diff_confirm_discard = false;
                        self.show_toast(
                            format!("Sent inline code review to {}", pane.agent.display_name()),
                            false,
                        );
                    }
                } else {
                    self.append_brief_to_scratchpad(&payload, false);
                    self.is_scratchpad_open = true;
                    self.git_ui.diff_modal = None;
                    self.git_ui.diff_confirm_discard = false;
                }
            }
        }

        let all_profiles = self.profile_mgr.list(None);
        if let Some(req) =
            render_launcher_modal(ctx, &mut self.launcher, &agent_list, &all_profiles)
        {
            let base_cwd = if req.cwd.is_empty() {
                cur_cwd.clone()
            } else {
                req.cwd
            };
            let profile_sel = ProfileSelection::Explicit(req.profile_id);
            if req.isolate_worktree {
                let slug = if req.worktree_slug.is_empty() {
                    req.agent.as_str().to_string()
                } else {
                    req.worktree_slug
                };
                let (tx, rx) = mpsc::channel();
                self.worktree_jobs.push(PendingWorktreeJob {
                    task_id: None,
                    rx,
                });
                let ws_id = self.ws_mgr.active_workspace_id.clone();
                let ctx_c = ctx.clone();
                let base_br_c = req.base_branch.clone();
                self.audit_logger.log(
                    AuditEventKind::WorktreeOp,
                    req.agent.display_name(),
                    &base_cwd,
                    RiskLevel::Low,
                    req.policy,
                    format!("Provisioning Launcher worktree '{slug}'"),
                );
                self.show_toast("Provisioning isolated Git worktree...", false);
                if let Err(e) = std::thread::Builder::new()
                    .name("aqro-launcher-worktree".into())
                    .spawn(move || {
                        let outcome =
                            provision_git_worktree_from(&base_cwd, &slug, base_br_c.as_deref());
                        let _ = tx.send(WorktreeJobResult {
                            ws_id,
                            custom_name: req.name.clone(),
                            agent: req.agent,
                            profile_sel,
                            base_cwd,
                            args: req.args,
                            split_dir: req.split_dir,
                            policy: req.policy,
                            base_branch: base_br_c,
                            kanban_task: None,
                            pending_brief_text: None,
                            outcome,
                        });
                        ctx_c.request_repaint();
                    })
                {
                    self.worktree_jobs.pop();
                    self.show_toast(format!("Failed spawning worktree thread: {e}"), true);
                }
            } else {
                self.mode = WorkspaceMode::Code;
                self.spawn_pane_with_selection(
                    None,
                    None,
                    req.agent,
                    profile_sel,
                    &base_cwd,
                    None,
                    req.args,
                    req.split_dir,
                    req.policy,
                    req.base_branch,
                    req.name,
                    false,
                );
            }
        }

        if let Some(wiz_cfg) = render_project_wizard(
            ctx,
            &mut self.wizard_open,
            &mut self.wizard_state,
            &self.skill_lib,
            &self.vault_mgr,
        ) {
            self.handle_wizard_completed(wiz_cfg);
        }

        render_skill_library_modal(ctx, &mut self.skill_modal, &self.skill_lib, &cur_cwd);

        if let Some(prof) =
            render_profiles_modal(ctx, &mut self.profiles_modal, &mut self.profile_mgr)
        {
            self.mode = WorkspaceMode::Code;
            let def_policy = self.task_mgr.settings.default_policy;
            self.spawn_pane_with_selection(
                None,
                None,
                prof.agent,
                ProfileSelection::Explicit(Some(prof.id)),
                &cur_cwd,
                None,
                Vec::new(),
                SplitDirection::Horizontal,
                def_policy,
                None,
                None,
                false,
            );
        }

        let active_panes_snapshot = self.ws_mgr.active().panes.clone();
        if let Some((target_ids, command, submit_enter)) =
            render_broadcast_modal(ctx, &mut self.broadcast_modal, &active_panes_snapshot)
        {
            let policy = self.task_mgr.settings.default_policy;
            let verdict = evaluate_command_risk(&command, policy);
            if verdict.level == RiskLevel::Critical {
                self.audit_logger.log(
                    AuditEventKind::PolicyBlock,
                    "Broadcast",
                    &cur_cwd,
                    verdict.level,
                    policy,
                    format!("Blocked critical broadcast: {}", Self::summarize_text_for_audit(&command)),
                );
                self.show_toast(
                    format!("Broadcast blocked ({:?}): {}", verdict.level, verdict.reason),
                    true,
                );
            } else {
                let mut sent = 0usize;
                let mut skipped_exited = 0usize;
                for pid in target_ids {
                    if let Some(pn) = active_panes_snapshot.get(&pid) {
                        if let Some(sess) = self.pty_mgr.get(&pn.session_id) {
                            if sess.is_exited().is_some() {
                                skipped_exited += 1;
                            } else {
                                sess.paste_and_submit(&command, submit_enter);
                                sent += 1;
                            }
                        } else {
                            skipped_exited += 1;
                        }
                    }
                }
                self.audit_logger.log(
                    AuditEventKind::Broadcast,
                    format!("{sent} pane(s)"),
                    &cur_cwd,
                    verdict.level,
                    policy,
                    Self::summarize_text_for_audit(&command),
                );
                if sent == 0 {
                    self.show_toast(
                        "No live agent panes received broadcast (selected panes exited)",
                        true,
                    );
                } else if skipped_exited > 0 {
                    self.show_toast(
                        format!(
                            "Broadcast sent to {sent} pane(s) ({skipped_exited} exited skipped)"
                        ),
                        false,
                    );
                } else {
                    self.show_toast(format!("Broadcast sent to {sent} pane(s)"), false);
                }
            }
        }

        render_shortcuts_modal(ctx, &mut self.shortcuts_open);

        if let Some(mut tpl_state) = self.template_preview.take() {
            if tpl_state.open {
                let active_pane = self.ws_mgr.active_pane().cloned();
                let mut status_lines = Vec::new();
                for f in &self.git_status.staged {
                    status_lines.push(format!("M(staged) {}", f.path));
                }
                for f in &self.git_status.unstaged {
                    status_lines.push(format!("M {}", f.path));
                }
                for f in &self.git_status.untracked {
                    status_lines.push(format!("? {}", f.path));
                }
                let clipboard = if tpl_state.template.to_ascii_lowercase().contains("{{clipboard}}")
                {
                    arboard::Clipboard::new()
                        .and_then(|mut c| c.get_text())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let base_ctx = PromptContext {
                    cwd: cur_cwd.clone(),
                    branch: self.git_status.branch.clone(),
                    worktree: active_pane
                        .as_ref()
                        .and_then(|pn| pn.worktree_branch.clone())
                        .unwrap_or_default(),
                    git_status: status_lines.join("\n"),
                    diff: self
                        .git_ui
                        .diff_modal
                        .as_ref()
                        .map(|d| d.diff.clone())
                        .unwrap_or_default(),
                    active_file_content: String::new(),
                    selection: String::new(),
                    clipboard,
                    agent: active_pane
                        .as_ref()
                        .map(|pn| pn.agent.display_name().to_string())
                        .unwrap_or_default(),
                    profile: active_pane
                        .as_ref()
                        .and_then(|pn| pn.profile_alias.clone())
                        .unwrap_or_default(),
                    inputs: HashMap::new(),
                };
                if let Some((rendered, submit_enter)) =
                    render_template_preview_modal(ctx, &mut tpl_state, &base_ctx)
                {
                    if let Some(pane) = active_pane {
                        if let Some(sess) = self.pty_mgr.get(&pane.session_id) {
                            if self.dispatch_text_to_session(
                                &sess,
                                Some(&pane),
                                &rendered,
                                submit_enter,
                                true,
                                AuditEventKind::PromptDispatch,
                            ) {
                                self.show_toast("Dispatched interpolated template prompt", false);
                            }
                        }
                    } else {
                        self.show_toast("No active terminal pane to receive template", true);
                    }
                }
            }
            if tpl_state.open {
                self.template_preview = Some(tpl_state);
            }
        }

        match render_handoff_modal(ctx, &mut self.handoff_modal, &active_panes_snapshot) {
            HandoffAction::None => {}
            HandoffAction::SendToPane {
                target_pane_id,
                payload,
                submit_enter,
            } => {
                if let Some(pane) = self.find_pane_across_workspaces(&target_pane_id) {
                    if let Some(sess) = self.pty_mgr.get(&pane.session_id) {
                        if self.dispatch_text_to_session(
                            &sess,
                            Some(&pane),
                            &payload,
                            submit_enter,
                            false,
                            AuditEventKind::PromptDispatch,
                        ) {
                            self.show_toast(
                                format!("Sent handoff to {}", pane_display_name(&pane)),
                                false,
                            );
                        }
                    } else {
                        self.show_toast("Target pane has no live session — wake it first", true);
                    }
                }
            }
            HandoffAction::SpawnAndSend {
                agent,
                cwd,
                isolate_worktree,
                payload,
            } => {
                let policy = self.task_mgr.settings.default_policy;
                let base_cwd = if cwd.trim().is_empty() {
                    cur_cwd.clone()
                } else {
                    cwd
                };
                if isolate_worktree {
                    let slug = format!("handoff-{}", agent.as_str());
                    let (tx, rx) = mpsc::channel();
                    self.worktree_jobs.push(PendingWorktreeJob {
                        task_id: None,
                        rx,
                    });
                    let ws_id = self.ws_mgr.active_workspace_id.clone();
                    let ctx_c = ctx.clone();
                    self.audit_logger.log(
                        AuditEventKind::WorktreeOp,
                        agent.display_name(),
                        &base_cwd,
                        RiskLevel::Low,
                        policy,
                        format!("Provisioning handoff worktree '{slug}'"),
                    );
                    self.show_toast("Provisioning handoff worktree...", false);
                    if let Err(e) = std::thread::Builder::new()
                        .name("aqro-handoff-worktree".into())
                        .spawn(move || {
                            let outcome = provision_git_worktree_from(&base_cwd, &slug, None);
                            let _ = tx.send(WorktreeJobResult {
                                ws_id,
                                custom_name: None,
                                agent,
                                profile_sel: ProfileSelection::AutoDefault,
                                base_cwd,
                                args: Vec::new(),
                                split_dir: SplitDirection::Horizontal,
                                policy,
                                base_branch: None,
                                kanban_task: None,
                                pending_brief_text: Some(payload),
                                outcome,
                            });
                            ctx_c.request_repaint();
                        })
                    {
                        self.worktree_jobs.pop();
                        self.show_toast(format!("Failed spawning worktree thread: {e}"), true);
                    }
                } else {
                    self.mode = WorkspaceMode::Code;
                    if let Some((pane_id, session_id, is_fb)) = self.spawn_pane_with_selection(
                        None,
                        None,
                        agent,
                        ProfileSelection::AutoDefault,
                        &base_cwd,
                        None,
                        Vec::new(),
                        SplitDirection::Horizontal,
                        policy,
                        None,
                        None,
                        false,
                    ) {
                        if agent == AgentType::Custom || is_fb {
                            self.append_brief_to_scratchpad(&payload, is_fb);
                        } else {
                            let now = Instant::now();
                            self.pending_briefs.push(PendingBrief {
                                session_id,
                                pane_id,
                                brief: payload,
                                min_ready_at: now + Duration::from_millis(1200),
                                deadline_at: now + Duration::from_secs(7),
                            });
                        }
                    }
                }
            }
        }

        render_audit_log_modal(ctx, &mut self.audit_modal, &self.audit_logger);

        if let RenameAction::Save {
            pane_id,
            name,
            handle,
            color_idx,
        } = render_rename_popup(ctx, &mut self.rename_popup, &self.ws_mgr.workspaces)
        {
            self.apply_pane_rename(&pane_id, name, handle, color_idx);
        }

        match render_resume_dialog(
            ctx,
            &mut self.resume_dialog,
            self.task_mgr.settings.startup_resume,
        ) {
            ResumeDialogAction::None | ResumeDialogAction::KeepDormant => {}
            ResumeDialogAction::ResumeSelected(ids) | ResumeDialogAction::ResumeAll(ids) => {
                if !ids.is_empty() {
                    let count = ids.len();
                    self.enqueue_staggered_wakes(ids, WakeStrategy::Resume);
                    self.next_wake_at = None;
                    self.process_wake_queue(ctx);
                    if !self.wake_queue.is_empty() {
                        self.show_toast(format!("Resuming {count} session(s)..."), false);
                    }
                }
            }
            ResumeDialogAction::StartFreshClear => {
                self.start_fresh_clear_dormant(ctx);
            }
            ResumeDialogAction::SetStartupResume(mode) => {
                self.task_mgr.settings.startup_resume = mode;
                self.task_mgr.save_settings();
            }
        }

        match render_settings_modal(
            ctx,
            &mut self.settings_modal,
            &mut self.task_mgr.settings,
        ) {
            SettingsAction::None => {}
            SettingsAction::Changed => {
                self.task_mgr.save_settings();
            }
            SettingsAction::ThemeChanged(new_theme) => {
                self.theme = new_theme;
                self.task_mgr.save_settings();
                apply_theme_visuals(ctx, self.theme);
            }
            SettingsAction::TestNotification => {
                self.task_mgr.save_settings();
                self.attention.request_test();
            }
        }

        let urgent_pane_ids: Vec<String> = fleet_entries
            .iter()
            .filter(|e| e.state == AgentActivityState::NeedsYou)
            .map(|e| e.pane_id.clone())
            .collect();
        let spotlight_ctx = SpotlightContext {
            workspaces: &self.ws_mgr.workspaces,
            projects: &projects,
            tasks: &self.task_mgr.tasks,
            worktrees: &self.git_ui.worktrees,
            frecency: Some(&self.task_mgr.settings.frecency),
            urgent_pane_ids,
        };
        if let Some(spot_act) = render_omni_spotlight(ctx, &mut self.palette_ui, &spotlight_ctx) {
            self.task_mgr.record_frecency(&spot_act.frecency_key());
            match spot_act {
                SpotlightAction::Command(cmd) => {
                    self.execute_palette_cmd(ctx, cmd, fleet_summary.first_urgent);
                }
                SpotlightAction::JumpPane { ws_id, pane_id } => {
                    self.jump_to_pane(&ws_id, &pane_id);
                }
                SpotlightAction::SwitchWorktree { path, branch } => {
                    let target_norm = normalize_key(&path);
                    let existing = self.ws_mgr.workspaces.iter().find_map(|ws| {
                        ws.panes
                            .values()
                            .find(|pn| normalize_key(&pn.cwd) == target_norm)
                            .map(|pn| (ws.id.clone(), pn.id.clone()))
                    });
                    if let Some((ws_id, pane_id)) = existing {
                        self.jump_to_pane(&ws_id, &pane_id);
                    } else if Path::new(&path).is_dir() {
                        self.mode = WorkspaceMode::Code;
                        let br_opt = if branch.is_empty() || branch == "(detached)" {
                            None
                        } else {
                            Some(branch)
                        };
                        self.spawn_pane_in_workspace(
                            None,
                            AgentType::Custom,
                            None,
                            &path,
                            br_opt,
                            Vec::new(),
                            SplitDirection::Horizontal,
                        );
                    } else {
                        self.show_toast(format!("Worktree path not found on disk: {path}"), true);
                    }
                }
                SpotlightAction::OpenTask { task_id } => {
                    self.board_ui.selected_task_id = Some(task_id);
                    self.mode = WorkspaceMode::Board;
                    self.session_dirty = true;
                }
                SpotlightAction::SelectProject(proj) => {
                    self.select_project(proj);
                }
            }
        }

        if render_quit_confirm_modal(ctx, &mut self.quit_confirm_open, busy_agents) {
            self.allow_immediate_quit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Sync focus again if a modal action spawned/closed panes or switched modes/workspaces.
        self.sync_terminal_focus(ctx, false);

        // Debounced session state persistence (2s idle after layout/workspace mutations)
        if self.task_mgr.settings.restore_sessions
            && self.session_dirty
            && self.last_session_save.elapsed() >= Duration::from_secs(2)
        {
            self.persist_session_state(false);
        }

        // Toast Banner (top-center below 44px header, painted directly on Foreground layer so clicks pass through)
        if let Some((ref msg, is_err, ts)) = self.toast {
            if ts.elapsed() < Duration::from_millis(3200) {
                let screen = ctx.screen_rect();
                let max_toast_w = (screen.width() - 48.0).clamp(180.0, 360.0);
                let pad_x = 14.0;
                let pad_y = 6.0;
                let text_col = if is_err {
                    p.status_error
                } else {
                    p.fg_primary
                };
                let stroke_col = if is_err {
                    p.status_error
                } else {
                    p.accent_primary
                };
                // Keep full message in `self.toast` while rendering a compact <=2-line banner
                let compact = msg
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" • ");
                let display_msg = if compact.chars().count() > 140 {
                    let prefix: String = compact.chars().take(139).collect();
                    format!("{prefix}…")
                } else if compact.is_empty() {
                    msg.clone()
                } else {
                    compact
                };
                let font_id = egui::FontId::proportional(12.0);
                let wrap_w = (max_toast_w - pad_x * 2.0).max(80.0);
                let galley = ctx.fonts(|f| f.layout(display_msg, font_id, text_col, wrap_w));
                let box_w = (galley.size().x + pad_x * 2.0).min(max_toast_w);
                let box_h = galley.size().y + pad_y * 2.0;
                let toast_rect = egui::Rect::from_min_size(
                    Pos2::new(
                        (screen.center().x - box_w * 0.5).max(screen.left() + 8.0),
                        (screen.top() + 45.0)
                            .min((screen.bottom() - box_h - 8.0).max(screen.top() + 4.0)),
                    ),
                    egui::vec2(box_w, box_h),
                );
                let painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    egui::Id::new("aqro_toast_banner"),
                ));
                painter.rect(
                    toast_rect,
                    CornerRadius::same(8),
                    p.bg_card,
                    Stroke::new(1.2, stroke_col),
                    egui::StrokeKind::Inside,
                );
                painter.galley(
                    Pos2::new(toast_rect.left() + pad_x, toast_rect.top() + pad_y),
                    galley,
                    text_col,
                );
            } else {
                self.toast = None;
            }
        }

        // Subtle outer 1px window frame border for frameless mode
        if !is_win_maximized {
            let screen = ctx.screen_rect();
            ctx.layer_painter(egui::LayerId::new(
                Order::Foreground,
                egui::Id::new("frameless_outer_stroke"),
            ))
            .rect_stroke(
                screen,
                CornerRadius::ZERO,
                Stroke::new(1.0, crate::theme::border_subtle()),
                egui::StrokeKind::Inside,
            );
        }

        let needs_fleet_tick = fleet_entries
            .iter()
            .any(|e| e.state == AgentActivityState::Working)
            || self.ws_mgr.workspaces.iter().any(|ws| {
                ws.panes.values().any(|p| {
                    self.pty_mgr.get(&p.session_id).is_some_and(|s| {
                        s.is_exited().is_none()
                            && s.started_at.elapsed() < Duration::from_millis(1500)
                    })
                })
            });
        if needs_fleet_tick {
            ctx.request_repaint_after(Duration::from_millis(500));
        } else if let Some((_, _, ts)) = self.toast {
            let rem = Duration::from_millis(3200)
                .saturating_sub(ts.elapsed())
                .max(Duration::from_millis(50));
            ctx.request_repaint_after(rem);
        }
    }
}

impl eframe::App for AqroApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.render_ui_frame(ctx);
    }

    /// Fully transparent clear so the floating bubble window gets real per-pixel alpha.
    /// The main window is still opaque: every pixel of it is covered by painted panels.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.attention.shutdown();
        if self.scratchpad_ui.dirty {
            let _ = self
                .vault_mgr
                .try_save_scratchpad(&self.scratchpad_ui.scratchpad_text);
            self.scratchpad_ui.dirty = false;
        }
        self.pending_briefs.clear();
        if self.task_mgr.settings.restore_sessions {
            self.persist_session_state(true);
        } else {
            self.task_mgr.clear_all_runtime_links();
        }
        self.pty_mgr.kill_all();
        self.audit_logger.flush();
    }
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn validate_batch_safe_args(bin: &str, args: &[String]) -> Result<(), String> {
    let has_batch_meta = |s: &str| {
        s.chars().any(|c| {
            matches!(
                c,
                '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '(' | ')' | ';' | '\t' | '\n' | '\r' | '\0'
            )
        })
    };
    if has_batch_meta(bin) {
        return Err("Rejected unsafe batch metacharacter in editor path".to_string());
    }
    for a in args {
        if has_batch_meta(a) {
            return Err("Rejected unsafe batch metacharacter in file path argument".to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod app_security_tests {
    use super::*;

    #[test]
    fn batch_editor_validation_blocks_cmd_injection_metacharacters() {
        assert!(validate_batch_safe_args(
            r"C:\Tools\code.cmd",
            &["--goto".into(), r"C:\repo\src\main.rs:12:1".into()]
        )
        .is_ok());

        for bad in [
            "src/a&calc.rs",
            "src/a|calc.rs",
            "src/%OS%.rs",
            "src/!PATH!.rs",
            "src/a^b.rs",
            "src/a(b).rs",
            "src/a;b.rs",
            "src/a\"b.rs",
            "src/a\tb.rs",
        ] {
            assert!(
                validate_batch_safe_args(r"C:\Tools\code.cmd", &[bad.to_string()]).is_err(),
                "expected rejection for batch arg {bad:?}"
            );
        }
        assert!(
            validate_batch_safe_args(r"C:\Tools\ed(1).cmd", &["src/main.rs".into()]).is_err()
        );
    }

    #[test]
    fn init_with_home_wires_os_keyring_flag_cleanly() {
        let dir = std::env::temp_dir().join(format!("aqro_keyring_flag_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = Context::default();

        let test_app = AqroApp::new_with_ctx_and_home(ctx.clone(), dir.clone());
        assert!(!test_app.uses_os_keyring());
        drop(test_app);

        let prod_app = AqroApp::init_with_home(ctx, dir.clone(), true);
        assert!(prod_app.uses_os_keyring());
        drop(prod_app);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<(String, egui::Rect)>) {
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::epaint::Shape::Vec(items) => {
                    for s in items {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in shapes {
            walk(&cs.shape, out);
        }
    }

    #[test]
    fn step_1_2_rename_flow_visibility_and_persistence() {
        let dir = std::env::temp_dir().join(format!(
            "aqro_step12_ui_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = Context::default();
        let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), dir.clone());
        let step = |app: &mut AqroApp, ctx: &Context, events: Vec<egui::Event>| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            raw.focused = true;
            let out = ctx.run(raw, |ctx| {
                app.render_ui_frame(ctx);
            });
            let mut texts = Vec::new();
            collect_shape_texts(&out.shapes, &mut texts);
            texts
        };

        // Launcher Name field renders and produces LaunchRequest with validated name
        app.open_launcher();
        app.launcher.agent = AgentType::Claude;
        app.launcher.name = "Architect".to_string();
        let launcher_texts = step(&mut app, &ctx, vec![]);
        assert!(
            launcher_texts.iter().any(|(t, _)| t.contains("Name (Optional)")),
            "Launcher must display Name field"
        );
        app.launcher.open = false;

        // Add two panes (Claude 1 and AGY 1) and link p1 to a Board task
        let p1 = app.ws_mgr.insert_pane_into_workspace(
            None,
            "sess-1".into(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = app.ws_mgr.insert_pane_into_workspace(
            None,
            "sess-2".into(),
            AgentType::Agy,
            "AGY".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let ws_id = app.ws_mgr.active_workspace_id.clone();
        let task = app
            .task_mgr
            .add_task("Implement F1", "Build rename flow", AgentType::Claude, false);
        app.task_mgr
            .attach_dispatch(&task.id, ws_id, p1.clone(), None);

        // Initial frame shows auto-name "Claude 1" in pane header and sidebar fleet
        let initial_texts = step(&mut app, &ctx, vec![]);
        let title_rect = initial_texts
            .iter()
            .find(|(t, r)| t == "Claude 1" && r.left() > 240.0)
            .map(|(_, r)| *r)
            .expect("Claude 1 title in pane header");
        assert!(
            initial_texts.iter().any(|(t, r)| t == "Claude 1" && r.left() < 240.0),
            "Claude 1 must appear in sidebar fleet list"
        );

        // Double-click pane header title -> opens Rename popup
        let pos = title_rect.center();
        let _ = step(
            &mut app,
            &ctx,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(app.rename_popup.open, "Double-clicking pane header title must open rename popup");
        assert_eq!(app.rename_popup.pane_id, p1);

        // Esc cancels without changing name
        let _ = step(
            &mut app,
            &ctx,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!app.rename_popup.open);
        assert_eq!(app.ws_mgr.active().panes[&p1].custom_title.as_deref(), Some("Claude 1"));

        // Reopen via OpenRename action, rename to "Builder" + color_idx=3, press Enter -> saves
        app.open_rename_for_pane(&p1);
        let _ = step(&mut app, &ctx, vec![]);
        let _ = step(
            &mut app,
            &ctx,
            vec![
                egui::Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL | Modifiers::COMMAND,
                },
                egui::Event::Key {
                    key: Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::Text("Builder".into()),
            ],
        );
        app.rename_popup.color_idx = 3;
        let _ = step(
            &mut app,
            &ctx,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!app.rename_popup.open);
        assert!(app.session_dirty);
        let renamed = &app.ws_mgr.active().panes[&p1];
        assert_eq!(renamed.custom_title.as_deref(), Some("Builder"));
        assert_eq!(renamed.role_alias.as_deref(), Some("@builder"));
        assert_eq!(renamed.color_idx, Some(3));

        // 1 & 2: Code mode shows "Builder" and "@builder" in pane header and sidebar fleet list
        let code_texts = step(&mut app, &ctx, vec![]);
        assert!(code_texts.iter().any(|(t, r)| t == "Builder" && r.left() > 240.0));
        assert!(code_texts.iter().any(|(t, r)| t == "@builder" && r.left() > 240.0));
        assert!(code_texts.iter().any(|(t, r)| t == "Builder" && r.left() < 240.0));

        // 3: Omni-Spotlight @panes shows "Builder (@builder)"
        app.open_command_palette();
        app.palette_ui.query = "@".to_string();
        let _ = step(&mut app, &ctx, vec![]);
        let spot_texts = step(&mut app, &ctx, vec![]);
        assert!(
            spot_texts
                .iter()
                .any(|(t, _)| t.contains("Pane: Builder (@builder)")),
            "Omni-Spotlight @panes must show renamed pane; got {:?}",
            spot_texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()
        );
        app.palette_ui.open = false;

        // 4: Handoff modal shows "Builder (@builder)" as source and target
        app.open_handoff_for_pane(&p2);
        app.handoff_modal.target_pane_id = Some(p1.clone());
        let _ = step(&mut app, &ctx, vec![]);
        let handoff_texts = step(&mut app, &ctx, vec![]);
        assert!(
            handoff_texts
                .iter()
                .any(|(t, _)| t.contains("Builder (@builder)")),
            "Handoff modal must show renamed pane; got {:?}",
            handoff_texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()
        );
        app.handoff_modal.open = false;

        // 5: Board task card shows "Builder (@builder)"
        app.mode = WorkspaceMode::Board;
        let _ = step(&mut app, &ctx, vec![]);
        let board_texts = step(&mut app, &ctx, vec![]);
        assert!(
            board_texts
                .iter()
                .any(|(t, _)| t.contains("Builder (@builder)")),
            "Board task card must show linked pane name; got {:?}",
            board_texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()
        );

        // Persist and reload into a fresh AqroApp -> name, handle, color_idx survive
        app.persist_session_state(false);
        drop(app);

        let ctx2 = Context::default();
        let reloaded = AqroApp::new_with_ctx_and_home(ctx2, dir.clone());
        let restored_p1 = &reloaded.ws_mgr.active().panes[&p1];
        assert_eq!(restored_p1.custom_title.as_deref(), Some("Builder"));
        assert_eq!(restored_p1.role_alias.as_deref(), Some("@builder"));
        assert_eq!(restored_p1.color_idx, Some(3));
        drop(reloaded);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn step_2_2_app_discovery_channel_and_s18_duplicate_guards() {
        let dir = std::env::temp_dir().join(format!(
            "aqro_step22_ui_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = Context::default();
        let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), dir.clone());
        app.discovery_worker = NativeDiscoveryWorker::with_delays(
            Some(ctx.clone()),
            [
                Duration::from_secs(30),
                Duration::from_secs(60),
                Duration::from_secs(120),
            ],
        );

        let codex_home = dir.join("codex_store");
        std::fs::create_dir_all(&codex_home).unwrap();
        let db_path = codex_home.join("state_5.sqlite");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY,
                cwd TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                created_at_ms INTEGER NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0
            );",
        )
        .unwrap();

        let cwd = r"C:\repo\app22".to_string();
        let p1 = app.ws_mgr.insert_pane_into_workspace(
            None,
            "sess-codex-1".into(),
            AgentType::Codex,
            "CODEX".into(),
            None,
            None,
            cwd.clone(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = app.ws_mgr.insert_pane_into_workspace(
            None,
            "sess-codex-2".into(),
            AgentType::Codex,
            "CODEX".into(),
            None,
            None,
            cwd.clone(),
            vec![],
            SplitDirection::Horizontal,
        );

        let spawn_ms = 1_796_226_000_000_i64;
        let env_paths = DiscoverEnvPaths {
            codex_home: Some(codex_home),
            ..Default::default()
        };
        app.schedule_native_discovery(
            "sess-codex-1".to_string(),
            DiscoverCtx {
                pane_id: p1.clone(),
                agent: AgentType::Codex,
                cwd: cwd.clone(),
                profile_id: None,
                spawn_at: spawn_ms / 1000,
                spawn_at_ms: spawn_ms,
                env_paths: env_paths.clone(),
            },
        );

        conn.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, 0)",
            rusqlite::params![
                "01a2374d-9999-8888-7777-666666665555",
                r"\\?\C:\repo\app22",
                spawn_ms / 1000 + 1,
                spawn_ms + 1_000
            ],
        )
        .unwrap();

        // Trigger on-exit probe off the UI thread and poll results on UI thread
        app.discovery_worker.trigger_on_exit(&p1, "sess-codex-1");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            app.poll_native_discovery(&ctx);
            if app.ws_mgr.active().panes[&p1].native.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let p1_native = app.ws_mgr.active().panes[&p1]
            .native
            .clone()
            .expect("p1 native session must be populated from background discovery");
        assert_eq!(p1_native.id, "01a2374d-9999-8888-7777-666666665555");
        assert!(p1_native.exact);
        assert!(app.session_dirty);

        // Duplicate-ownership guard: p2 must NOT claim the same native ID already owned by p1
        app.schedule_native_discovery(
            "sess-codex-2".to_string(),
            DiscoverCtx {
                pane_id: p2.clone(),
                agent: AgentType::Codex,
                cwd,
                profile_id: None,
                spawn_at: spawn_ms / 1000,
                spawn_at_ms: spawn_ms,
                env_paths,
            },
        );
        app.discovery_worker.trigger_on_exit(&p2, "sess-codex-2");
        std::thread::sleep(Duration::from_millis(80));
        app.poll_native_discovery(&ctx);
        assert!(
            app.ws_mgr.active().panes[&p2].native.is_none(),
            "p2 must not steal a native session ID already claimed by p1"
        );

        // Persist and reload -> p1 native survives on PaneState
        app.persist_session_state(false);
        drop(conn);
        drop(app);

        let ctx2 = Context::default();
        let reloaded = AqroApp::new_with_ctx_and_home(ctx2, dir.clone());
        assert_eq!(
            reloaded.ws_mgr.active().panes[&p1]
                .native
                .as_ref()
                .map(|n| n.id.as_str()),
            Some("01a2374d-9999-8888-7777-666666665555")
        );
        drop(reloaded);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_native_session_not_live_twice() {
        let dir = std::env::temp_dir().join(format!(
            "aqro_s21_live_twice_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let work = dir.join("repo");
        std::fs::create_dir_all(&work).unwrap();
        let work_str = work.to_string_lossy().into_owned();

        let shared_uuid = "33333333-3333-4333-8333-333333333333".to_string();
        let native_ref = crate::types::NativeSessionRef {
            id: shared_uuid.clone(),
            exact: true,
            profile_id: None,
            captured_at: 1_700_000_000,
        };

        let ctx = Context::default();
        let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), dir.clone());
        let p1 = app.ws_mgr.insert_pane_into_workspace(
            None,
            String::new(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            work_str.clone(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = app.ws_mgr.insert_pane_into_workspace(
            None,
            String::new(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            work_str.clone(),
            vec![],
            SplitDirection::Vertical,
        );
        for (pid, name, handle, ref_opt) in [
            (&p1, "Builder", "@builder", Some(native_ref.clone())),
            (&p2, "Reviewer", "@reviewer", Some(native_ref)),
        ] {
            let p = app.ws_mgr.active_mut().panes.get_mut(pid).unwrap();
            p.lifecycle = PaneLifecycle::Dormant {
                last_exit: Some(0),
                snapshot_lines: Vec::new(),
            };
            p.custom_title = Some(name.to_string());
            p.role_alias = Some(handle.to_string());
            p.native = ref_opt;
        }

        // Wake first pane -> succeeds and registers native session lock
        assert!(app.wake_pane(&ctx, &p1, WakeStrategy::Resume, false));
        assert!(matches!(
            app.ws_mgr.active().panes[&p1].lifecycle,
            PaneLifecycle::Live
        ));

        // Wake second pane with the same native session ID -> REFUSED (S21)
        assert!(!app.wake_pane(&ctx, &p2, WakeStrategy::Resume, false));
        assert!(matches!(
            app.ws_mgr.active().panes[&p2].lifecycle,
            PaneLifecycle::Dormant { .. }
        ));
        let toast_msg = app
            .toast
            .as_ref()
            .map(|(m, _, _)| m.clone())
            .unwrap_or_default();
        assert!(
            toast_msg.contains("already running in @builder"),
            "expected S21 refusal toast mentioning @builder, got: {toast_msg:?}"
        );

        // Explicit --resume <same-uuid> spawn is also refused while p1 is live
        assert!(app
            .spawn_pane_in_workspace(
                None,
                AgentType::Claude,
                None,
                &work_str,
                None,
                vec!["--resume".into(), shared_uuid],
                SplitDirection::Horizontal,
            )
            .is_none());

        // Closing p1 releases the S21 registry lock -> p2 can now wake
        app.remove_pane_with_cleanup(&ctx, &p1);
        assert!(app.wake_pane(&ctx, &p2, WakeStrategy::Resume, false));
        assert!(matches!(
            app.ws_mgr.active().panes[&p2].lifecycle,
            PaneLifecycle::Live
        ));

        app.pty_mgr.kill_all();
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn step_2_3_startup_resume_dialog_staggered_wake_and_last_active() {
        let dir = std::env::temp_dir().join(format!(
            "aqro_step23_resume_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let home = dir.join("home");
        let work = dir.join("repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let work_str = work.to_string_lossy().into_owned();

        // Phase 1: spawn 2 live panes, let PTY emit output, save -> samples last_active_at
        let (p1, p2);
        {
            let ctx = Context::default();
            let mut app = AqroApp::new_with_ctx_and_home(ctx, home.clone());
            p1 = app
                .spawn_pane_in_workspace(
                    None,
                    AgentType::Custom,
                    None,
                    &work_str,
                    None,
                    vec![],
                    SplitDirection::Horizontal,
                )
                .unwrap()
                .0;
            p2 = app
                .spawn_pane_in_workspace(
                    None,
                    AgentType::Custom,
                    None,
                    &work_str,
                    None,
                    vec![],
                    SplitDirection::Vertical,
                )
                .unwrap()
                .0;
            // Clear last_active_at so we verify persist_session_state samples from PTY output
            for pid in [&p1, &p2] {
                app.ws_mgr.active_mut().panes.get_mut(pid).unwrap().last_active_at = None;
            }
            let s1 = app.ws_mgr.active().panes[&p1].session_id.clone();
            let s2 = app.ws_mgr.active().panes[&p2].session_id.clone();
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                let r1 = app.pty_mgr.get(&s1).and_then(|s| s.last_output_epoch_secs());
                let r2 = app.pty_mgr.get(&s2).and_then(|s| s.last_output_epoch_secs());
                if r1.is_some() && r2.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            eframe::App::on_exit(&mut app, None);
        }

        // Phase 2: default StartupResume::Ask opens Welcome-back dialog and spawns 0 PTYs
        {
            let ctx = Context::default();
            let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), home.clone());
            assert_eq!(app.task_mgr.settings.startup_resume, StartupResume::Ask);
            assert!(app.resume_dialog.open);
            assert_eq!(app.resume_dialog.rows.len(), 2);
            assert!(app.wake_queue.is_empty());
            assert!(app.ws_mgr.active().panes[&p1].last_active_at.is_some());

            // Test Never setting + StartFreshClear doesn't mutate when we test Keep dormant
            app.resume_dialog.close();
            assert!(!app.resume_dialog.open);

            app.task_mgr.settings.startup_resume = StartupResume::Never;
            app.task_mgr.save_settings();
            eframe::App::on_exit(&mut app, None);
        }

        // Phase 3: StartupResume::Never keeps panes dormant with no dialog
        {
            let ctx = Context::default();
            let mut app = AqroApp::new_with_ctx_and_home(ctx, home.clone());
            assert_eq!(app.task_mgr.settings.startup_resume, StartupResume::Never);
            assert!(!app.resume_dialog.open);
            assert!(app.wake_queue.is_empty());

            app.task_mgr.settings.startup_resume = StartupResume::Auto;
            app.task_mgr.save_settings();
            eframe::App::on_exit(&mut app, None);
        }

        // Phase 4: StartupResume::Auto queues staggered wakes (1 pane per 250ms)
        {
            let ctx = Context::default();
            let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), home.clone());
            assert_eq!(app.task_mgr.settings.startup_resume, StartupResume::Auto);
            assert!(!app.resume_dialog.open);
            assert_eq!(app.wake_queue.len(), 2);

            let step_frame = |app: &mut AqroApp, ctx: &Context| {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    app.render_ui_frame(ctx);
                });
            };
            let live_panes = |app: &AqroApp| -> usize {
                app.ws_mgr
                    .active()
                    .panes
                    .values()
                    .filter(|p| matches!(p.lifecycle, PaneLifecycle::Live))
                    .count()
            };

            // First frame wakes exactly 1 pane, leaving 1 in the staggered queue
            step_frame(&mut app, &ctx);
            assert_eq!(live_panes(&app), 1);
            assert_eq!(app.wake_queue.len(), 1);

            // Immediate second frame before 250ms does NOT wake the 2nd pane yet
            step_frame(&mut app, &ctx);
            assert_eq!(live_panes(&app), 1);
            assert_eq!(app.wake_queue.len(), 1);

            // After 250ms elapses, next frame wakes the 2nd pane
            std::thread::sleep(Duration::from_millis(270));
            step_frame(&mut app, &ctx);
            assert_eq!(live_panes(&app), 2);
            assert!(app.wake_queue.is_empty());

            // Test start_fresh_clear_dormant clears dormant panes
            app.pty_mgr.kill_all();
            for p in app.ws_mgr.active_mut().panes.values_mut() {
                p.lifecycle = PaneLifecycle::Dormant {
                    last_exit: Some(0),
                    snapshot_lines: Vec::new(),
                };
                p.session_id.clear();
            }
            app.start_fresh_clear_dormant(&ctx);
            assert!(app.ws_mgr.active().panes.is_empty());

            app.pty_mgr.kill_all();
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
