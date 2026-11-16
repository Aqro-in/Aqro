use egui::{Context, CornerRadius, Key, Margin, Modifiers, Pos2, RichText, Stroke};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::managers::agents::AgentDetector;
use crate::managers::git::{provision_git_worktree, GitEvent, GitRequest, GitWorker};
use crate::managers::profiles::ProfileManager;
use crate::managers::projects::{normalize_key, ProjectManager};
use crate::managers::prompts::PromptVaultManager;
use crate::managers::pty::PtyManager;
use crate::managers::skills::SkillLibrary;
use crate::managers::tasks::TaskBoardManager;
use crate::theme::{apply_theme_visuals, install_fonts_once, paint_modal_scrim, palette};
use crate::tiling::WorkspaceManager;
use crate::types::{
    AgentActivityState, AgentTask, AgentType, GitCommit, GitStatus, NewProjectWizardState, Project,
    SplitDirection, SquadPreset, ThemePreset, WorkspaceMode,
};
use crate::ui::board_view::{render_board_view, BoardAction, BoardUiState};
use crate::ui::drawers::{
    render_diff_modal, render_git_drawer, render_scratchpad_drawer, DiffModalState,
    GitDrawerAction, GitUiState, ScratchpadAction, ScratchpadUiState,
};
use crate::ui::header::{
    handle_frameless_resize_edges, render_header, render_workspace_bar, FleetSummary,
    HeaderAction, WorkspaceBarAction,
};
use crate::ui::modals::{
    render_broadcast_modal, render_command_palette, render_launcher_modal, render_profiles_modal,
    render_project_wizard, render_quit_confirm_modal, render_shortcuts_modal,
    render_skill_library_modal, BroadcastState, LauncherState, PaletteCommand, PaletteState,
    ProfilesModalState, SkillModalState,
};
use crate::ui::sidebar::{collect_fleet_entries, render_project_sidebar, SidebarAction};
use crate::ui::terminal_view::{terminal_canvas_id, PaneUiState};
use crate::ui::thread_view::{render_thread_view, ThreadAction, ThreadUiState};
use crate::ui::tiling_grid::{render_tiling_grid, DragSnapState, GridAction};

pub struct PendingBrief {
    pub session_id: String,
    pub brief: String,
    pub min_ready_at: Instant,
    pub deadline_at: Instant,
}

struct WorktreeJobResult {
    ws_id: String,
    agent: AgentType,
    profile_id: Option<String>,
    base_cwd: String,
    args: Vec<String>,
    split_dir: SplitDirection,
    kanban_task: Option<AgentTask>,
    outcome: Result<(String, String), String>,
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
    pub ws_mgr: WorkspaceManager,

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
    worktree_rx: Option<Receiver<WorktreeJobResult>>,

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
    pub shortcuts_open: bool,
    pub quit_confirm_open: bool,
    pub allow_immediate_quit: bool,

    pub toast: Option<(String, bool, Instant)>,
}

impl AqroApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new_with_ctx(cc.egui_ctx.clone())
    }

    pub fn new_with_ctx(egui_ctx: Context) -> Self {
        install_fonts_once(&egui_ctx);

        let task_mgr = TaskBoardManager::new();
        let initial_theme = task_mgr.settings.theme;
        let initial_collapsed = task_mgr.settings.sidebar_collapsed;
        apply_theme_visuals(&egui_ctx, initial_theme);

        let project_mgr = ProjectManager::new();
        let initial_cwd = project_mgr
            .list()
            .first()
            .map(|p| p.path.clone())
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap_or_else(|_| std::path::PathBuf::from("."))
                    .to_string_lossy()
                    .to_string()
            });

        let vault_mgr = PromptVaultManager::new();
        let initial_scratchpad = vault_mgr.load_scratchpad();
        let git_worker = GitWorker::new(egui_ctx.clone());
        git_worker.send(GitRequest::Refresh {
            cwd: initial_cwd.clone(),
        });

        Self {
            agent_detector: AgentDetector::new(),
            profile_mgr: ProfileManager::new(),
            project_mgr,
            vault_mgr,
            skill_lib: SkillLibrary::new(),
            task_mgr,
            pty_mgr: PtyManager::new(egui_ctx),
            git_worker,
            ws_mgr: WorkspaceManager::new(),
            mode: WorkspaceMode::Code,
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
            worktree_rx: None,
            is_git_open: false,
            git_status: GitStatus::default(),
            git_commits: Vec::new(),
            git_branches: Vec::new(),
            git_ui: GitUiState::new(),
            last_git_cwd: initial_cwd,
            last_git_poll: Instant::now(),
            is_scratchpad_open: false,
            scratchpad_ui: ScratchpadUiState::new(initial_scratchpad),
            launcher: LauncherState::default(),
            wizard_open: false,
            wizard_state: NewProjectWizardState::default(),
            skill_modal: SkillModalState::default(),
            profiles_modal: ProfilesModalState::default(),
            broadcast_modal: BroadcastState::default(),
            palette_ui: PaletteState::default(),
            shortcuts_open: false,
            quit_confirm_open: false,
            allow_immediate_quit: false,
            toast: None,
        }
    }

    fn active_cwd(&self) -> String {
        self.ws_mgr
            .active_pane()
            .map(|p| p.cwd.clone())
            .unwrap_or_else(|| self.fallback_cwd.clone())
    }

    fn any_window_modal_open(&self) -> bool {
        self.launcher.open
            || self.wizard_open
            || self.skill_modal.open
            || self.profiles_modal.open
            || self.broadcast_modal.open
            || self.palette_ui.open
            || self.shortcuts_open
            || self.quit_confirm_open
            || self.git_ui.diff_modal.is_some()
    }

    fn any_modal_open(&self) -> bool {
        self.any_window_modal_open() || self.renaming_ws.is_some()
    }

    /// True if any non-terminal input widget (e.g., Sidebar filter, Git commit box, Scratchpad, Search) holds focus
    fn non_terminal_widget_focused(&self, ctx: &Context) -> bool {
        let active_term_canvas = self
            .ws_mgr
            .active()
            .active_pane_id
            .as_deref()
            .map(terminal_canvas_id);
        match ctx.memory(|m| m.focused()) {
            None => false,
            Some(fid) => Some(fid) != active_term_canvas,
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
        let resolved_profile = profile_id.or_else(|| {
            if agent == AgentType::Custom {
                None
            } else {
                self.profile_mgr.default_for(agent).map(|p| p.id)
            }
        });

        let profile_alias = resolved_profile
            .as_deref()
            .and_then(|pid| self.profile_mgr.get(pid))
            .map(|p| p.alias);

        let scoped_env = self.profile_mgr.scoped_env(resolved_profile.as_deref());
        match self.pty_mgr.spawn(agent, cwd, &args, scoped_env, 100, 30) {
            Ok(sess) => {
                let title = match &profile_alias {
                    Some(al) => format!("{} [{al}]", agent.short_badge()),
                    None => agent.short_badge().to_string(),
                };
                self.fallback_cwd = sess.cwd.clone();
                let sid = sess.id.clone();
                let is_fb = sess.is_fallback_shell;
                let pane_id = self.ws_mgr.insert_pane_splitting_target(
                    target_ws_id,
                    explicit_split_target,
                    sid.clone(),
                    agent,
                    title,
                    resolved_profile,
                    profile_alias,
                    sess.cwd.clone(),
                    args,
                    split_dir,
                );

                let ws_id = target_ws_id
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| self.ws_mgr.active_workspace_id.clone());
                if let Some(wt_br) = worktree_branch {
                    if let Some(ws) = self.ws_mgr.workspaces.iter_mut().find(|w| w.id == ws_id) {
                        if let Some(p) = ws.panes.get_mut(&pane_id) {
                            p.worktree_branch = Some(wt_br);
                        }
                    }
                }

                if is_fb {
                    self.show_toast(
                        format!(
                            "'{}' CLI not found on PATH — opened fallback system shell",
                            agent.as_str()
                        ),
                        false,
                    );
                }

                self.git_worker.send(GitRequest::Refresh {
                    cwd: sess.cwd.clone(),
                });
                Some((pane_id, sid))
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

        if task.isolate_worktree {
            let (tx, rx) = mpsc::channel();
            self.worktree_rx = Some(rx);
            let cwd_c = base_cwd.clone();
            let slug_c = task.title.clone();
            let ctx_c = ctx.clone();
            let agent = task.agent;
            self.show_toast("Provisioning isolated Git worktree...", false);
            std::thread::Builder::new()
                .name("aqro-worktree-provision".into())
                .spawn(move || {
                    let outcome = provision_git_worktree(&cwd_c, &slug_c);
                    let _ = tx.send(WorktreeJobResult {
                        ws_id,
                        agent,
                        profile_id: None,
                        base_cwd: cwd_c,
                        args: Vec::new(),
                        split_dir: SplitDirection::Horizontal,
                        kanban_task: Some(task),
                        outcome,
                    });
                    ctx_c.request_repaint();
                })
                .ok();
            return;
        }

        self.finish_kanban_spawn(ws_id, task, base_cwd, None);
    }

    fn finish_kanban_spawn(
        &mut self,
        ws_id: String,
        task: AgentTask,
        target_cwd: String,
        wt_branch: Option<String>,
    ) {
        let base_cwd = self.active_cwd();
        if let Some((pane_id, session_id)) = self.spawn_pane_in_workspace(
            Some(&ws_id),
            task.agent,
            None,
            &target_cwd,
            wt_branch,
            Vec::new(),
            SplitDirection::Horizontal,
        ) {
            let wt_record = if target_cwd != base_cwd {
                Some(target_cwd)
            } else {
                None
            };
            self.task_mgr
                .attach_dispatch(&task.id, ws_id, pane_id, wt_record);

            let formatted_brief = format!(
                "Task: {}\n\n{}",
                task.title.trim(),
                task.brief.trim()
            );
            let now = Instant::now();
            self.pending_briefs.push(PendingBrief {
                session_id,
                brief: formatted_brief,
                min_ready_at: now + Duration::from_millis(1200),
                deadline_at: now + Duration::from_secs(7),
            });

            self.mode = WorkspaceMode::Code;
            self.show_toast(
                format!("Dispatched {} on '{}'", task.agent.short_badge(), task.title),
                false,
            );
        }
    }

    fn split_pane(&mut self, target_pane_id: Option<&str>, dir: SplitDirection) {
        let source_pane = target_pane_id
            .and_then(|tid| self.ws_mgr.active().panes.get(tid))
            .or_else(|| self.ws_mgr.active_pane())
            .cloned();

        let (agent, prof, cwd) = match source_pane {
            Some(p) => (p.agent, p.profile_id, p.cwd),
            None => (AgentType::Agy, None, self.active_cwd()),
        };
        self.spawn_pane_splitting_target(
            None,
            target_pane_id,
            agent,
            prof,
            &cwd,
            None,
            Vec::new(),
            dir,
        );
    }

    fn restart_pane(&mut self, pane_id: &str) {
        let Some(pane) = self.ws_mgr.active().panes.get(pane_id).cloned() else {
            return;
        };
        self.pty_mgr.kill(&pane.session_id);
        let env = self.profile_mgr.scoped_env(pane.profile_id.as_deref());
        match self.pty_mgr.spawn(pane.agent, &pane.cwd, &pane.args, env, 100, 30) {
            Ok(new_sess) => {
                if let Some(p) = self.ws_mgr.active_mut().panes.get_mut(pane_id) {
                    p.session_id = new_sess.id.clone();
                }
            }
            Err(e) => self.show_toast(e, true),
        }
    }

    fn jump_to_pane(&mut self, ws_id: &str, pane_id: &str) {
        self.ws_mgr.switch_workspace(ws_id);
        self.ws_mgr.focus_pane(pane_id);
        if self.mode == WorkspaceMode::Board {
            self.mode = WorkspaceMode::Code;
        }
    }

    fn open_launcher(&mut self) {
        self.launcher.cwd = self.active_cwd();
        if let Some(def) = self.profile_mgr.default_for(self.launcher.agent) {
            self.launcher.profile_id = def.id;
        }
        self.launcher.open = true;
    }

    fn open_project_wizard(&mut self) {
        let cur = self.active_cwd();
        let parent = std::path::Path::new(&cur)
            .parent()
            .unwrap_or_else(|| std::path::Path::new(&cur))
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
        if let Some(picked) = rfd::FileDialog::new().set_directory(&cur).pick_folder() {
            let path_str = picked.to_string_lossy().to_string();
            let folder_name = picked
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Project".to_string());
            self.project_mgr
                .register(Some(&folder_name), &path_str, AgentType::Agy, Vec::new());
            let ws_id = self.ws_mgr.create_workspace(Some(&folder_name));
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
        }
    }

    fn select_project(&mut self, proj: Project) {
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
            self.ws_mgr.switch_workspace(&ws_id);
        } else {
            let ws_id = self.ws_mgr.create_workspace(Some(&proj.name));
            self.spawn_pane_in_workspace(
                Some(&ws_id),
                proj.default_agent,
                proj.default_profile_id,
                &proj.path,
                None,
                Vec::new(),
                SplitDirection::Horizontal,
            );
        }
        self.fallback_cwd = proj.path;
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
            PaletteCommand::SwitchMode(m) => self.mode = m,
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
            PaletteCommand::SplitRight => self.split_pane(None, SplitDirection::Horizontal),
            PaletteCommand::SplitDown => self.split_pane(None, SplitDirection::Vertical),
            PaletteCommand::ToggleMaximize => {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.ws_mgr.toggle_maximize(&pid);
                }
            }
            PaletteCommand::ToggleFloat => {
                if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                    self.ws_mgr.toggle_floating(&pid);
                }
            }
            PaletteCommand::EqualizeSplits => self.ws_mgr.equalize_splits(),
            PaletteCommand::RotateLayout => self.ws_mgr.rotate_layout(),
            PaletteCommand::NewWorkspace => {
                self.ws_mgr.create_workspace(None);
            }
            PaletteCommand::ToggleGit => self.is_git_open = !self.is_git_open,
            PaletteCommand::ToggleScratchpad => {
                self.is_scratchpad_open = !self.is_scratchpad_open;
            }
            PaletteCommand::ToggleSkills => self.skill_modal.open = !self.skill_modal.open,
            PaletteCommand::ToggleProfiles => self.profiles_modal.open = !self.profiles_modal.open,
            PaletteCommand::OpenBroadcast => {
                self.broadcast_modal.selected_pane_ids =
                    self.ws_mgr.active().panes.keys().cloned().collect();
                self.broadcast_modal.open = true;
            }
            PaletteCommand::OpenShortcuts => self.shortcuts_open = true,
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
            self.palette_ui.open = !self.palette_ui.open;
            self.palette_ui.query.clear();
            self.palette_ui.request_focus = self.palette_ui.open;
            return;
        }

        if !self.any_modal_open() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Num1)) {
                self.mode = WorkspaceMode::Code;
                return;
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Num2)) {
                self.mode = WorkspaceMode::Board;
                return;
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Num3)) {
                self.mode = WorkspaceMode::Thread;
                return;
            }
        }

        let text_widget_focused = self.any_modal_open() || self.non_terminal_widget_focused(ctx);
        if text_widget_focused {
            return;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
            self.open_existing_folder();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::B)) {
            self.broadcast_modal.selected_pane_ids =
                self.ws_mgr.active().panes.keys().cloned().collect();
            self.broadcast_modal.open = !self.broadcast_modal.open;
            return;
        }
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::CTRL, Key::B) || i.consume_key(Modifiers::ALT, Key::B)
        }) {
            self.toggle_sidebar();
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Slash)) {
            self.shortcuts_open = !self.shortcuts_open;
            return;
        }

        let alt_shift = Modifiers::ALT | Modifiers::SHIFT;
        if ctx.input_mut(|i| i.consume_key(alt_shift, Key::H)) {
            self.split_pane(None, SplitDirection::Horizontal);
        } else if ctx.input_mut(|i| i.consume_key(alt_shift, Key::V)) {
            self.split_pane(None, SplitDirection::Vertical);
        } else if ctx.input_mut(|i| {
            i.consume_key(alt_shift, Key::ArrowRight) || i.consume_key(alt_shift, Key::ArrowDown)
        }) {
            self.ws_mgr.move_active_spatial(true);
        } else if ctx.input_mut(|i| {
            i.consume_key(alt_shift, Key::ArrowLeft) || i.consume_key(alt_shift, Key::ArrowUp)
        }) {
            self.ws_mgr.move_active_spatial(false);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::U)) {
            if let Some((ws_id, pid)) = first_urgent {
                self.jump_to_pane(&ws_id, &pid);
            }
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::T)) {
            self.cycle_theme(ctx);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::N)) {
            self.open_launcher();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::O)) {
            self.open_project_wizard();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::G)) {
            self.is_git_open = !self.is_git_open;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::S)) {
            self.skill_modal.open = !self.skill_modal.open;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::P)) {
            self.profiles_modal.open = !self.profiles_modal.open;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::C)) {
            self.is_scratchpad_open = !self.is_scratchpad_open;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::E)) {
            self.ws_mgr.equalize_splits();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::R)) {
            self.ws_mgr.rotate_layout();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F)) {
            if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                self.ws_mgr.toggle_floating(&pid);
            }
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::M)) {
            if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                self.ws_mgr.toggle_maximize(&pid);
            }
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::W)) {
            if let Some(pid) = self.ws_mgr.active().active_pane_id.clone() {
                self.pane_ui.remove(&pid);
                if let Some(sid) = self.ws_mgr.remove_pane(&pid) {
                    self.pty_mgr.kill(&sid);
                }
            }
        } else if ctx.input_mut(|i| {
            i.consume_key(Modifiers::ALT, Key::L)
                || i.consume_key(Modifiers::ALT, Key::J)
                || i.consume_key(Modifiers::ALT, Key::ArrowRight)
                || i.consume_key(Modifiers::ALT, Key::ArrowDown)
        }) {
            self.ws_mgr.navigate_focus(true);
        } else if ctx.input_mut(|i| {
            i.consume_key(Modifiers::ALT, Key::H)
                || i.consume_key(Modifiers::ALT, Key::K)
                || i.consume_key(Modifiers::ALT, Key::ArrowLeft)
                || i.consume_key(Modifiers::ALT, Key::ArrowUp)
        }) {
            self.ws_mgr.navigate_focus(false);
        } else {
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
                    self.ws_mgr.switch_by_index(idx);
                    break;
                }
            }
        }
    }

    pub fn render_ui_frame(&mut self, ctx: &Context) {
        let p = palette();

        // Poll completed background Git Worktree provisioning jobs
        if let Some(job) = self.worktree_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.worktree_rx = None;
            let (target_cwd, wt_branch) = match job.outcome {
                Ok((wt_path, br)) => (wt_path, Some(br)),
                Err(e) => {
                    self.show_toast(
                        format!("Worktree skipped ({e}) — using active directory"),
                        true,
                    );
                    (job.base_cwd.clone(), None)
                }
            };
            if let Some(task) = job.kanban_task {
                self.finish_kanban_spawn(job.ws_id, task, target_cwd, wt_branch);
            } else {
                self.mode = WorkspaceMode::Code;
                self.spawn_pane_in_workspace(
                    Some(&job.ws_id),
                    job.agent,
                    job.profile_id,
                    &target_cwd,
                    wt_branch,
                    job.args,
                    job.split_dir,
                );
            }
        }

        // Dispatch queued Kanban briefs safely once the target CLI agent finishes initializing
        let now = Instant::now();
        let queued = std::mem::take(&mut self.pending_briefs);
        let mut remaining = Vec::new();
        for pb in queued {
            let Some(sess) = self.pty_mgr.get(&pb.session_id) else {
                continue;
            };
            if sess.is_exited().is_some() {
                continue;
            }
            // SECURITY GUARD: Never execute natural-language briefs as shell commands in a fallback shell!
            if sess.is_fallback_shell {
                if !self.scratchpad_ui.scratchpad_text.is_empty() {
                    self.scratchpad_ui.scratchpad_text.push_str("\n\n---\n\n");
                }
                self.scratchpad_ui.scratchpad_text.push_str(&pb.brief);
                self.vault_mgr
                    .save_scratchpad(&self.scratchpad_ui.scratchpad_text);
                self.show_toast(
                    "Fallback shell detected — brief saved to Scratchpad instead of executing as shell commands",
                    true,
                );
                continue;
            }
            if now >= pb.min_ready_at && (sess.is_ready_for_brief() || now >= pb.deadline_at) {
                sess.paste_and_submit(&pb.brief, true);
            } else {
                ctx.request_repaint_after(Duration::from_millis(220));
                remaining.push(pb);
            }
        }
        self.pending_briefs = remaining;

        // Collect Herdr Live Fleet Rollup across all workspaces
        let terminal_visible = self.mode != WorkspaceMode::Board;
        let fleet_entries = collect_fleet_entries(
            &self.ws_mgr.workspaces,
            &self.ws_mgr.active_workspace_id,
            terminal_visible,
            &self.pty_mgr,
        );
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
            first_urgent: fleet_entries
                .iter()
                .find(|e| e.state == AgentActivityState::NeedsYou)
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

        // Periodic / CWD-driven non-blocking Git status sync
        let cur_cwd = self.active_cwd();
        if cur_cwd != self.last_git_cwd || self.last_git_poll.elapsed() > Duration::from_secs(4) {
            self.last_git_cwd = cur_cwd.clone();
            self.last_git_poll = Instant::now();
            self.git_worker
                .send(GitRequest::Refresh { cwd: cur_cwd.clone() });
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
                GitEvent::DiffLoaded {
                    title,
                    file_path,
                    diff,
                    staged,
                } => {
                    self.git_ui.diff_modal = Some(DiffModalState {
                        title,
                        file_path,
                        diff,
                        staged,
                    });
                }
                GitEvent::Notice { message, is_error } => {
                    self.show_toast(message, is_error);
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
            HeaderAction::SetMode(m) => self.mode = m,
            HeaderAction::OpenNewProject => self.open_project_wizard(),
            HeaderAction::OpenExistingFolder => self.open_existing_folder(),
            HeaderAction::OpenCommandPalette => {
                self.palette_ui.open = true;
                self.palette_ui.query.clear();
                self.palette_ui.request_focus = true;
            }
            HeaderAction::OpenLauncher => self.open_launcher(),
            HeaderAction::JumpToPane { ws_id, pane_id } => self.jump_to_pane(&ws_id, &pane_id),
            HeaderAction::ToggleGit => self.is_git_open = !self.is_git_open,
            HeaderAction::EqualizeSplits => self.ws_mgr.equalize_splits(),
            HeaderAction::RotateLayout => self.ws_mgr.rotate_layout(),
            HeaderAction::OpenBroadcast => {
                self.broadcast_modal.selected_pane_ids =
                    self.ws_mgr.active().panes.keys().cloned().collect();
                self.broadcast_modal.open = true;
            }
            HeaderAction::ToggleScratchpad => {
                self.is_scratchpad_open = !self.is_scratchpad_open;
            }
            HeaderAction::ToggleSkills => self.skill_modal.open = !self.skill_modal.open,
            HeaderAction::ToggleProfiles => self.profiles_modal.open = !self.profiles_modal.open,
            HeaderAction::CycleTheme => self.cycle_theme(ctx),
            HeaderAction::OpenShortcuts => self.shortcuts_open = !self.shortcuts_open,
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
            SidebarAction::RevealInExplorer(path) => ProjectManager::reveal_in_explorer(&path),
            SidebarAction::DeleteProject(id) => {
                self.project_mgr.remove(&id);
            }
        }

        // Right Scratchpad & Prompt Vault Drawer
        if self.is_scratchpad_open {
            let has_active = self.ws_mgr.active_pane().is_some();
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
                ScratchpadAction::SendToActiveTerminal(txt) => {
                    if let Some(pane) = self.ws_mgr.active_pane() {
                        if let Some(sess) = self.pty_mgr.get(&pane.session_id) {
                            sess.paste_text(&txt);
                            self.show_toast("Pasted prompt into active terminal", false);
                        }
                    }
                }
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
                GitDrawerAction::Request(r) => self.git_worker.send(r),
            }
        }

        // Workspace Tab Strip
        let mut ws_action = WorkspaceBarAction::None;
        egui::TopBottomPanel::top("aqro_workspace_bar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                ws_action = render_workspace_bar(
                    ui,
                    &self.ws_mgr.workspaces,
                    &self.ws_mgr.active_workspace_id,
                    &self.pty_mgr,
                    &mut self.renaming_ws,
                );
            });

        match ws_action {
            WorkspaceBarAction::None => {}
            WorkspaceBarAction::Switch(id) => self.ws_mgr.switch_workspace(&id),
            WorkspaceBarAction::New => {
                self.ws_mgr.create_workspace(None);
            }
            WorkspaceBarAction::Delete(id) => {
                if let Some(ws) = self.ws_mgr.workspaces.iter().find(|w| w.id == id) {
                    for pid in ws.panes.keys() {
                        self.pane_ui.remove(pid);
                    }
                }
                for sid in self.ws_mgr.delete_workspace(&id) {
                    self.pty_mgr.kill(&sid);
                }
            }
            WorkspaceBarAction::StartRename(id, cur) => {
                self.renaming_ws = Some((id, cur));
            }
            WorkspaceBarAction::CommitRename(id, name) => {
                self.ws_mgr.rename_workspace(&id, &name);
                self.renaming_ws = None;
            }
            WorkspaceBarAction::CancelRename => {
                self.renaming_ws = None;
            }
        }

        let agent_list = self.agent_detector.list();

        // Central Mode Canvas: Code | Board | Thread
        let ws_snapshot = self.ws_mgr.active().clone();
        match self.mode {
            WorkspaceMode::Code => {
                let capture_terminal_keys =
                    !self.any_modal_open() && !self.non_terminal_widget_focused(ctx);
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

                match grid_act {
                    GridAction::None => {}
                    GridAction::FocusPane(pid) => self.ws_mgr.focus_pane(&pid),
                    GridAction::ClosePane(pid) => {
                        self.pane_ui.remove(&pid);
                        if let Some(sid) = self.ws_mgr.remove_pane(&pid) {
                            self.pty_mgr.kill(&sid);
                        }
                    }
                    GridAction::SplitPane(pid, dir) => self.split_pane(Some(&pid), dir),
                    GridAction::ResizeSplit(sid, ratio) => self.ws_mgr.resize_split(&sid, ratio),
                    GridAction::ToggleMaximize(pid) => self.ws_mgr.toggle_maximize(&pid),
                    GridAction::ToggleFloat(pid) => self.ws_mgr.toggle_floating(&pid),
                    GridAction::UpdateFloatRect(pid, r) => {
                        if let Some(pn) = self.ws_mgr.active_mut().panes.get_mut(&pid) {
                            pn.floating_rect = r;
                        }
                    }
                    GridAction::MovePane {
                        source_id,
                        target_id,
                        pos,
                    } => {
                        self.ws_mgr
                            .move_pane(&source_id, target_id.as_deref(), pos);
                    }
                    GridAction::RestartPane(pid) => self.restart_pane(&pid),
                    GridAction::ZoomPane(pid, delta) => {
                        if let Some(pn) = self.ws_mgr.active_mut().panes.get_mut(&pid) {
                            pn.font_size = (pn.font_size + delta).clamp(9.0, 24.0);
                        }
                    }
                    GridAction::QuickReply { session_id, bytes } => {
                        if let Some(sess) = self.pty_mgr.get(&session_id) {
                            sess.write_bytes(&bytes);
                        }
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
                }
            }
            WorkspaceMode::Thread => {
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
                    ThreadAction::SwitchToCodeMode => self.mode = WorkspaceMode::Code,
                    ThreadAction::FocusPane(pid) => self.ws_mgr.focus_pane(&pid),
                    ThreadAction::SendRawBytes { session_id, bytes } => {
                        if let Some(sess) = self.pty_mgr.get(&session_id) {
                            sess.write_bytes(&bytes);
                        }
                    }
                    ThreadAction::PastePrompt {
                        session_id,
                        text,
                        submit_enter,
                    } => {
                        if let Some(sess) = self.pty_mgr.get(&session_id) {
                            sess.paste_and_submit(&text, submit_enter);
                        }
                    }
                    ThreadAction::SaveSnapshotToScratchpad(snap) => {
                        if !self.scratchpad_ui.scratchpad_text.is_empty() {
                            self.scratchpad_ui.scratchpad_text.push_str("\n\n---\n\n");
                        }
                        self.scratchpad_ui.scratchpad_text.push_str(&snap);
                        self.vault_mgr
                            .save_scratchpad(&self.scratchpad_ui.scratchpad_text);
                        self.is_scratchpad_open = true;
                        self.show_toast("Saved thread snapshot to Scratchpad", false);
                    }
                    ThreadAction::OpenLauncher => self.open_launcher(),
                }
            }
        }

        // Translucent backdrop scrim when any modal window is active
        if self.any_window_modal_open() {
            paint_modal_scrim(ctx);
        }

        // Modals Layer
        if let Some(req) = render_diff_modal(ctx, &cur_cwd, &mut self.git_ui) {
            self.git_worker.send(req);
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
            if req.isolate_worktree {
                let slug = if req.worktree_slug.is_empty() {
                    req.agent.as_str().to_string()
                } else {
                    req.worktree_slug
                };
                let (tx, rx) = mpsc::channel();
                self.worktree_rx = Some(rx);
                let ws_id = self.ws_mgr.active_workspace_id.clone();
                let ctx_c = ctx.clone();
                self.show_toast("Provisioning isolated Git worktree...", false);
                std::thread::Builder::new()
                    .name("aqro-launcher-worktree".into())
                    .spawn(move || {
                        let outcome = provision_git_worktree(&base_cwd, &slug);
                        let _ = tx.send(WorktreeJobResult {
                            ws_id,
                            agent: req.agent,
                            profile_id: req.profile_id,
                            base_cwd,
                            args: req.args,
                            split_dir: req.split_dir,
                            kanban_task: None,
                            outcome,
                        });
                        ctx_c.request_repaint();
                    })
                    .ok();
            } else {
                self.mode = WorkspaceMode::Code;
                self.spawn_pane_in_workspace(
                    None,
                    req.agent,
                    req.profile_id,
                    &base_cwd,
                    None,
                    req.args,
                    req.split_dir,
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
            self.spawn_pane_in_workspace(
                None,
                prof.agent,
                Some(prof.id),
                &cur_cwd,
                None,
                Vec::new(),
                SplitDirection::Horizontal,
            );
        }

        let active_panes_snapshot = self.ws_mgr.active().panes.clone();
        if let Some((target_ids, command, submit_enter)) =
            render_broadcast_modal(ctx, &mut self.broadcast_modal, &active_panes_snapshot)
        {
            for pid in target_ids {
                if let Some(pn) = active_panes_snapshot.get(&pid) {
                    if let Some(sess) = self.pty_mgr.get(&pn.session_id) {
                        sess.paste_and_submit(&command, submit_enter);
                    }
                }
            }
        }

        if let Some(cmd) = render_command_palette(ctx, &mut self.palette_ui) {
            self.execute_palette_cmd(ctx, cmd, fleet_summary.first_urgent);
        }

        render_shortcuts_modal(ctx, &mut self.shortcuts_open);

        if render_quit_confirm_modal(ctx, &mut self.quit_confirm_open, busy_agents) {
            self.allow_immediate_quit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Toast Banner
        if let Some((ref msg, is_err, ts)) = self.toast {
            if ts.elapsed() < Duration::from_millis(3200) {
                let screen = ctx.screen_rect();
                let toast_pos = Pos2::new(
                    (screen.right() - 360.0).max(16.0),
                    (screen.bottom() - 48.0).max(16.0),
                );
                egui::Area::new(egui::Id::new("aqro_toast_banner"))
                    .fixed_pos(toast_pos)
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(
                                1.2,
                                if is_err {
                                    p.status_error
                                } else {
                                    p.accent_primary
                                },
                            ))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(14, 7))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(msg)
                                        .color(if is_err {
                                            p.status_error
                                        } else {
                                            p.fg_primary
                                        })
                                        .size(12.0),
                                );
                            });
                    });
            } else {
                self.toast = None;
            }
        }

        // Subtle outer 1px window frame border for frameless mode
        if !is_win_maximized {
            let screen = ctx.screen_rect();
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("frameless_outer_stroke"),
            ))
            .rect_stroke(
                screen,
                CornerRadius::ZERO,
                Stroke::new(1.0, crate::theme::border_subtle()),
                egui::StrokeKind::Inside,
            );
        }

        if !fleet_entries.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

impl eframe::App for AqroApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.render_ui_frame(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.pty_mgr.kill_all();
    }
}
