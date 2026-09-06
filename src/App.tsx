import React, { useState, useEffect, useCallback } from 'react';
import { Header } from './components/Header';
import { WorkspaceBar } from './components/WorkspaceBar';
import { ProjectSidebar } from './components/ProjectSidebar';
import { TilingGrid } from './components/TilingGrid';
import { SessionLauncherModal } from './components/SessionLauncherModal';
import { ProjectWizard } from './components/wizard/ProjectWizard';
import { ProfilesModal } from './components/ProfilesModal';
import { SkillLibraryModal } from './components/SkillLibraryModal';
import { GitPanel } from './components/GitPanel';
import { CommandPalette } from './components/CommandPalette';
import { KeyboardShortcutsModal } from './components/KeyboardShortcutsModal';
import { ScratchpadDrawer } from './components/ScratchpadDrawer';
import { BroadcastModal } from './components/BroadcastModal';
import { useWorkspace } from './hooks/useWorkspace';
import {
  fetchGitStatus,
  fetchProfiles,
  fetchSkills,
  fetchProjects,
  registerProject,
  deleteProject,
  revealProjectInExplorer,
  selectNativeDirectory,
} from './services/api';
import { wsClient } from './services/websocket';
import { GitStatus, Profile, AgentType, Project, NewProjectWizardState } from './types';

export const App: React.FC = () => {
  const {
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    switchWorkspace,
    createNewWorkspace,
    deleteWorkspace,
    renameWorkspace,
    spawnNewPane,
    closePane,
    splitActivePane,
    resizeSplit,
    equalizeSplits,
    rotateLayout,
    restartPaneSession,
    broadcastInput,
    setActivePane,
    toggleMaximize,
    movePane,
    moveActivePaneSpatial,
    toggleFloating,
    updateFloatingRect,
    navigatePaneFocus,
  } = useWorkspace();

  // Projects State
  const [projects, setProjects] = useState<Project[]>([]);
  const [isProjectSidebarCollapsed, setIsProjectSidebarCollapsed] = useState<boolean>(() => {
    try {
      return localStorage.getItem('aqro_sidebar_collapsed') === 'true';
    } catch {
      return false;
    }
  });

  // Modals & Panels State
  const [isLauncherOpen, setIsLauncherOpen] = useState<boolean>(false);
  const [isNewProjectOpen, setIsNewProjectOpen] = useState<boolean>(false);
  const [isProfilesOpen, setIsProfilesOpen] = useState<boolean>(false);
  const [isSkillsOpen, setIsSkillsOpen] = useState<boolean>(false);
  const [isGitOpen, setIsGitOpen] = useState<boolean>(false);
  const [isPaletteOpen, setIsPaletteOpen] = useState<boolean>(false);
  const [isShortcutsOpen, setIsShortcutsOpen] = useState<boolean>(false);
  const [isScratchpadOpen, setIsScratchpadOpen] = useState<boolean>(false);
  const [isBroadcastOpen, setIsBroadcastOpen] = useState<boolean>(false);

  // Status & Counts
  const [gitStatus, setGitStatus] = useState<GitStatus | null>(null);
  const [skillsCount, setSkillsCount] = useState<number>(0);
  const [profilesCount, setProfilesCount] = useState<number>(0);

  // Active Pane CWD
  const activePane = activeWorkspace.activePaneId
    ? activeWorkspace.panes[activeWorkspace.activePaneId]
    : null;
  const activeCwd = activePane?.cwd || 'C:\\Users\\nambu\\OneDrive\\Desktop\\Projects\\aqro';

  const loadProjects = useCallback(() => {
    fetchProjects().then(setProjects).catch(() => {});
  }, []);

  const reloadCounts = useCallback(() => {
    fetchSkills().then((s) => setSkillsCount(s.length)).catch(() => {});
    fetchProfiles().then((p) => setProfilesCount(p.length)).catch(() => {});
    loadProjects();
  }, [loadProjects]);

  useEffect(() => {
    reloadCounts();
  }, [reloadCounts]);

  useEffect(() => {
    if (activeCwd) {
      fetchGitStatus(activeCwd).then(setGitStatus).catch(() => {});
    }
  }, [activeCwd]);

  // Global Keyboard Shortcuts Listener
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // Don't capture when typing in inputs/textareas
      const target = e.target as HTMLElement;
      if (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable) {
        if (e.key === 'Escape') {
          target.blur();
        }
        return;
      }

      // Command Palette: Ctrl+K, Ctrl+Shift+P, or F1
      if (
        ((e.ctrlKey || e.metaKey) && (e.key === 'k' || e.key === 'K')) ||
        (e.ctrlKey && e.shiftKey && (e.key === 'P' || e.key === 'p')) ||
        e.key === 'F1'
      ) {
        e.preventDefault();
        setIsPaletteOpen((prev) => !prev);
        return;
      }

      // Shortcuts Help: ? or Ctrl+/
      if (e.key === '?' || (e.ctrlKey && e.key === '/')) {
        e.preventDefault();
        setIsShortcutsOpen((prev) => !prev);
        return;
      }

      // Open Project Directory: Ctrl+O
      if ((e.ctrlKey || e.metaKey) && (e.key === 'o' || e.key === 'O')) {
        e.preventDefault();
        handleOpenProjectFolder();
        return;
      }

      // Toggle Project Sidebar: Ctrl+B or Alt+B
      if (((e.ctrlKey || e.metaKey) && (e.key === 'b' || e.key === 'B')) || (e.altKey && (e.key === 'b' || e.key === 'B'))) {
        e.preventDefault();
        handleToggleSidebar();
        return;
      }

      // Broadcast Modal: Ctrl+Shift+B
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && (e.key === 'B' || e.key === 'b')) {
        e.preventDefault();
        setIsBroadcastOpen((prev) => !prev);
        return;
      }

      // Alt modifier shortcuts (Hyprland tiling navigation)
      if (e.altKey) {
        // Alt + C: Toggle Scratchpad
        if (e.key === 'c' || e.key === 'C') {
          e.preventDefault();
          setIsScratchpadOpen((prev) => !prev);
          return;
        }

        // Alt + E: Equalize Splits
        if (e.key === 'e' || e.key === 'E') {
          e.preventDefault();
          equalizeSplits();
          return;
        }

        // Alt + R: Rotate Layout
        if (e.key === 'r' || e.key === 'R') {
          e.preventDefault();
          rotateLayout();
          return;
        }

        // Alt + O: New Project in New Dir
        if (e.key === 'o' || e.key === 'O') {
          e.preventDefault();
          setIsNewProjectOpen(true);
          return;
        }

        // Workspace switching: Alt + 1..9
        if (e.key >= '1' && e.key <= '9') {
          e.preventDefault();
          const idx = parseInt(e.key, 10) - 1;
          if (workspaces[idx]) {
            switchWorkspace(workspaces[idx].id);
          }
          return;
        }

        // Alt + N: New Session Launcher
        if (e.key === 'n' || e.key === 'N') {
          e.preventDefault();
          setIsLauncherOpen(true);
          return;
        }

        // Alt + G: Toggle Git Panel
        if (e.key === 'g' || e.key === 'G') {
          e.preventDefault();
          setIsGitOpen((prev) => !prev);
          return;
        }

        // Alt + S: Toggle Skill Library (if not Shift)
        if (!e.shiftKey && (e.key === 's' || e.key === 'S')) {
          e.preventDefault();
          setIsSkillsOpen((prev) => !prev);
          return;
        }

        // Alt + P: Toggle Profiles
        if (e.key === 'p' || e.key === 'P') {
          e.preventDefault();
          setIsProfilesOpen((prev) => !prev);
          return;
        }

        // Alt + F: Toggle Floating Mode for Active Pane
        if (e.key === 'f' || e.key === 'F') {
          e.preventDefault();
          if (activeWorkspace.activePaneId) {
            toggleFloating(activeWorkspace.activePaneId);
          }
          return;
        }

        // Alt + M: Maximize/Restore Pane
        if (e.key === 'm' || e.key === 'M') {
          e.preventDefault();
          if (activeWorkspace.activePaneId) {
            toggleMaximize(activeWorkspace.activePaneId);
          }
          return;
        }

        // Alt + W: Close Active Pane
        if (e.key === 'w' || e.key === 'W') {
          e.preventDefault();
          if (activeWorkspace.activePaneId) {
            closePane(activeWorkspace.activePaneId);
          }
          return;
        }

        // Alt + Shift + Arrow Keys: Move / Swap Active Window Spatially
        if (e.shiftKey && e.key === 'ArrowLeft') {
          e.preventDefault();
          moveActivePaneSpatial('left');
          return;
        }
        if (e.shiftKey && e.key === 'ArrowRight') {
          e.preventDefault();
          moveActivePaneSpatial('right');
          return;
        }
        if (e.shiftKey && e.key === 'ArrowUp') {
          e.preventDefault();
          moveActivePaneSpatial('up');
          return;
        }
        if (e.shiftKey && e.key === 'ArrowDown') {
          e.preventDefault();
          moveActivePaneSpatial('down');
          return;
        }

        // Alt + Shift + H: Split Horizontal
        if (e.shiftKey && (e.key === 'H' || e.key === 'h')) {
          e.preventDefault();
          splitActivePane('horizontal');
          return;
        }

        // Alt + Shift + V: Split Vertical
        if (e.shiftKey && (e.key === 'V' || e.key === 'v')) {
          e.preventDefault();
          splitActivePane('vertical');
          return;
        }

        // Alt + H / J / K / L or Arrow Keys: Focus Navigation
        if (e.key === 'ArrowRight' || e.key === 'l' || e.key === 'L' || e.key === 'ArrowDown' || e.key === 'j' || e.key === 'J') {
          e.preventDefault();
          navigatePaneFocus('next');
          return;
        }
        if (e.key === 'ArrowLeft' || e.key === 'h' || e.key === 'H' || e.key === 'ArrowUp' || e.key === 'k' || e.key === 'K') {
          e.preventDefault();
          navigatePaneFocus('prev');
          return;
        }
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [
    workspaces,
    activeWorkspace.activePaneId,
    switchWorkspace,
    splitActivePane,
    toggleMaximize,
    toggleFloating,
    moveActivePaneSpatial,
    closePane,
    navigatePaneFocus,
  ]);

  const handleToggleSidebar = () => {
    setIsProjectSidebarCollapsed((prev) => {
      const next = !prev;
      try {
        localStorage.setItem('aqro_sidebar_collapsed', String(next));
      } catch {}
      return next;
    });
  };

  const handleOpenNewProject = () => {
    setIsNewProjectOpen(true);
  };

  const handleOpenProjectFolder = async () => {
    const chosen = await selectNativeDirectory(activeCwd);
    if (chosen) {
      const folderName = chosen.split(/[\\/]/).filter(Boolean).pop() || 'Project';
      registerProject({ path: chosen, name: folderName }).then(loadProjects).catch(() => {});
      createNewWorkspace(folderName);
      spawnNewPane({
        agent: 'agy',
        cwd: chosen,
        splitDirection: 'horizontal',
      });
      fetchGitStatus(chosen).then(setGitStatus).catch(() => {});
    }
  };

  const handleProjectCreated = (projectPath: string, wizardConfig: NewProjectWizardState) => {
    registerProject({
      path: projectPath,
      name: wizardConfig.name,
      defaultAgent: Object.entries(wizardConfig.agentWindows)
        .filter(([, count]) => count > 0)
        .map(([agent]) => agent as AgentType)[0] || 'agy',
    }).then(loadProjects).catch(() => {});

    createNewWorkspace(wizardConfig.name);

    // Spawn panes for each agent type based on configured window counts
    let isFirst = true;
    const agentEntries = Object.entries(wizardConfig.agentWindows) as [AgentType, number][];
    for (const [agent, count] of agentEntries) {
      for (let i = 0; i < count; i++) {
        spawnNewPane({
          agent,
          cwd: projectPath,
          splitDirection: isFirst ? 'horizontal' : 'vertical',
        });
        isFirst = false;
      }
    }

    fetchGitStatus(projectPath).then(setGitStatus).catch(() => {});
  };

  const handleSelectProject = (project: Project) => {
    registerProject({ path: project.path, name: project.name }).then(loadProjects).catch(() => {});

    // Check if a workspace exists for this project path
    const existingWs = workspaces.find((ws) => {
      const paneCwd = ws.activePaneId ? ws.panes[ws.activePaneId]?.cwd : null;
      return paneCwd && paneCwd.replace(/[\\/]+$/, '').toLowerCase() === project.path.replace(/[\\/]+$/, '').toLowerCase();
    });

    if (existingWs) {
      switchWorkspace(existingWs.id);
    } else {
      createNewWorkspace(project.name);
      spawnNewPane({
        agent: project.defaultAgent || 'agy',
        cwd: project.path,
        splitDirection: 'horizontal',
      });
    }

    fetchGitStatus(project.path).then(setGitStatus).catch(() => {});
  };

  const handleQuickLaunch = (agent: AgentType) => {
    spawnNewPane({
      agent,
      cwd: activeCwd,
      splitDirection: 'horizontal',
    });
  };

  const handleReAuthenticate = (profile: Profile) => {
    setIsProfilesOpen(false);
    spawnNewPane({
      agent: profile.agent,
      profileId: profile.id,
      cwd: activeCwd,
      splitDirection: 'horizontal',
    });
  };

  return (
    <div className="h-screen w-screen flex flex-col bg-bg-base text-fg-primary overflow-hidden font-mono select-none">
      {/* Top Application Header */}
      <Header
        gitStatus={gitStatus}
        skillsCount={skillsCount}
        profilesCount={profilesCount}
        activeCwd={activeCwd}
        onOpenLauncher={() => setIsLauncherOpen(true)}
        onOpenNewProject={handleOpenNewProject}
        onOpenProjectFolder={handleOpenProjectFolder}
        onToggleGit={() => setIsGitOpen((prev) => !prev)}
        onToggleSkills={() => setIsSkillsOpen((prev) => !prev)}
        onToggleProfiles={() => setIsProfilesOpen((prev) => !prev)}
        onToggleScratchpad={() => setIsScratchpadOpen((prev) => !prev)}
        onOpenBroadcast={() => setIsBroadcastOpen(true)}
        onEqualizeSplits={equalizeSplits}
        onRotateLayout={rotateLayout}
        onOpenCommandPalette={() => setIsPaletteOpen(true)}
        onOpenShortcuts={() => setIsShortcutsOpen(true)}
        isGitOpen={isGitOpen}
        isSkillsOpen={isSkillsOpen}
        isProfilesOpen={isProfilesOpen}
        isScratchpadOpen={isScratchpadOpen}
      />

      {/* Main Workspace Body with Left Project Sidebar */}
      <div className="flex-1 flex min-h-0 overflow-hidden relative">
        {/* Left Sidebar: Project Manager */}
        <ProjectSidebar
          projects={projects}
          activeCwd={activeCwd}
          isCollapsed={isProjectSidebarCollapsed}
          onToggleCollapse={handleToggleSidebar}
          onSelectProject={handleSelectProject}
          onOpenNewProject={handleOpenNewProject}
          onOpenProjectFolder={handleOpenProjectFolder}
          onDeleteProject={async (id) => {
            await deleteProject(id);
            loadProjects();
          }}
          onRevealProject={async (p) => {
            await revealProjectInExplorer(p);
          }}
        />

        {/* Center/Right: Tab Workspace Bar & Tiling Grid */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden relative">
          {/* Workspace Bar (Hyprland Switcher) */}
          <WorkspaceBar
            workspaces={workspaces}
            activeWorkspaceId={activeWorkspaceId}
            onSwitchWorkspace={switchWorkspace}
            onNewWorkspace={() => createNewWorkspace()}
            onDeleteWorkspace={deleteWorkspace}
            onRenameWorkspace={renameWorkspace}
          />

          {/* Main Tiling Grid & Collapsible Git Panel */}
          <main className="flex-1 flex min-h-0 overflow-hidden relative">
            <div className="flex-1 h-full min-w-0 min-h-0 relative">
              <TilingGrid
                layout={activeWorkspace.layout}
                panes={activeWorkspace.panes}
                activePaneId={activeWorkspace.activePaneId}
                onFocusPane={setActivePane}
                onClosePane={closePane}
                onSplitPane={splitActivePane}
                onResizeSplit={resizeSplit}
                onToggleMaximize={toggleMaximize}
                onMovePane={movePane}
                onToggleFloat={toggleFloating}
                onUpdateFloatingRect={updateFloatingRect}
                onRestartPane={restartPaneSession}
                onOpenLauncher={() => setIsLauncherOpen(true)}
                onQuickLaunch={handleQuickLaunch}
                onOpenSkills={() => setIsSkillsOpen(true)}
              />
            </div>

            {/* Collapsible VS Code style Git Panel */}
            <GitPanel
              isOpen={isGitOpen}
              onClose={() => setIsGitOpen(false)}
              activeCwd={activeCwd}
              onStatusChange={setGitStatus}
            />

            {/* Shared Inter-Agent Scratchpad & Prompt Vault Drawer */}
            <ScratchpadDrawer
              isOpen={isScratchpadOpen}
              onClose={() => setIsScratchpadOpen(false)}
              activePaneId={activeWorkspace.activePaneId}
              activeSessionId={activePane?.sessionId || null}
              onSendToTerminal={(text) => {
                if (activePane?.sessionId) {
                  wsClient.sendPtyInput(activePane.sessionId, text);
                }
              }}
            />
          </main>
        </div>
      </div>

      {/* Multi-Cast Broadcast Input Modal */}
      <BroadcastModal
        isOpen={isBroadcastOpen}
        onClose={() => setIsBroadcastOpen(false)}
        panes={activeWorkspace.panes}
        onBroadcast={broadcastInput}
      />

      {/* Multi-Step Project Creation Wizard */}
      <ProjectWizard
        isOpen={isNewProjectOpen}
        onClose={() => setIsNewProjectOpen(false)}
        defaultTargetDir={activeCwd}
        onProjectCreated={handleProjectCreated}
      />

      <SessionLauncherModal
        isOpen={isLauncherOpen}
        onClose={() => setIsLauncherOpen(false)}
        onLaunch={spawnNewPane}
        defaultCwd={activeCwd}
      />

      <ProfilesModal
        isOpen={isProfilesOpen}
        onClose={() => setIsProfilesOpen(false)}
        onReAuthenticate={handleReAuthenticate}
        onProfilesUpdated={reloadCounts}
      />

      <SkillLibraryModal
        isOpen={isSkillsOpen}
        onClose={() => setIsSkillsOpen(false)}
        activeCwd={activeCwd}
        onSkillsUpdated={reloadCounts}
      />

      <CommandPalette
        isOpen={isPaletteOpen}
        onClose={() => setIsPaletteOpen(false)}
        onQuickLaunch={handleQuickLaunch}
        onOpenLauncher={() => setIsLauncherOpen(true)}
        onOpenNewProject={handleOpenNewProject}
        onOpenProjectFolder={handleOpenProjectFolder}
        onSplitHorizontal={() => splitActivePane('horizontal')}
        onSplitVertical={() => splitActivePane('vertical')}
        onToggleMaximize={() => {
          if (activeWorkspace.activePaneId) {
            toggleMaximize(activeWorkspace.activePaneId);
          }
        }}
        onMoveLeft={() => moveActivePaneSpatial('left')}
        onMoveRight={() => moveActivePaneSpatial('right')}
        onMoveUp={() => moveActivePaneSpatial('up')}
        onMoveDown={() => moveActivePaneSpatial('down')}
        onToggleFloating={() => {
          if (activeWorkspace.activePaneId) {
            toggleFloating(activeWorkspace.activePaneId);
          }
        }}
        onEqualizeSplits={equalizeSplits}
        onRotateLayout={rotateLayout}
        onToggleScratchpad={() => setIsScratchpadOpen((prev) => !prev)}
        onOpenBroadcast={() => setIsBroadcastOpen(true)}
        onToggleGit={() => setIsGitOpen((prev) => !prev)}
        onToggleSkills={() => setIsSkillsOpen((prev) => !prev)}
        onToggleProfiles={() => setIsProfilesOpen((prev) => !prev)}
        onNewWorkspace={() => createNewWorkspace()}
        onOpenShortcuts={() => setIsShortcutsOpen(true)}
      />

      <KeyboardShortcutsModal
        isOpen={isShortcutsOpen}
        onClose={() => setIsShortcutsOpen(false)}
      />
    </div>
  );
};

