import React, { useState, useRef, useEffect } from 'react';
import {
  Terminal,
  Plus,
  GitBranch,
  BookOpen,
  Users,
  Search,
  HelpCircle,
  Folder,
  FolderPlus,
  ChevronDown,
  ExternalLink,
  FileEdit,
  Radio,
  Columns,
  RotateCw,
} from 'lucide-react';
import { GitStatus } from '../types';

interface HeaderProps {
  gitStatus: GitStatus | null;
  skillsCount: number;
  profilesCount: number;
  activeCwd: string | null;
  onOpenLauncher: () => void;
  onOpenNewProject: () => void;
  onOpenProjectFolder: () => void;
  onToggleGit: () => void;
  onToggleSkills: () => void;
  onToggleProfiles: () => void;
  onToggleScratchpad: () => void;
  onOpenBroadcast: () => void;
  onEqualizeSplits: () => void;
  onRotateLayout: () => void;
  onOpenCommandPalette: () => void;
  onOpenShortcuts: () => void;
  isGitOpen: boolean;
  isSkillsOpen: boolean;
  isProfilesOpen: boolean;
  isScratchpadOpen: boolean;
}

export const Header: React.FC<HeaderProps> = ({
  gitStatus,
  skillsCount,
  profilesCount,
  activeCwd,
  onOpenLauncher,
  onOpenNewProject,
  onOpenProjectFolder,
  onToggleGit,
  onToggleSkills,
  onToggleProfiles,
  onToggleScratchpad,
  onOpenBroadcast,
  onEqualizeSplits,
  onRotateLayout,
  onOpenCommandPalette,
  onOpenShortcuts,
  isGitOpen,
  isSkillsOpen,
  isProfilesOpen,
  isScratchpadOpen,
}) => {
  const [isProjectMenuOpen, setIsProjectMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  const stagedCount = gitStatus?.staged?.length || 0;
  const unstagedCount = (gitStatus?.unstaged?.length || 0) + (gitStatus?.untracked?.length || 0);
  const branchName = gitStatus?.branch && gitStatus.branch !== 'none' ? gitStatus.branch : 'main';

  // Format short CWD folder name
  const folderName = activeCwd
    ? activeCwd.split(/[\\/]/).filter(Boolean).pop() || activeCwd
    : 'workspace';

  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setIsProjectMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  return (
    <header className="flex items-center justify-between px-3 h-11 bg-bg-surface border-b border-border-subtle select-none text-xs">
      {/* Left: Branding & Current Project Selector */}
      <div className="flex items-center gap-2.5">
        <div className="flex items-center gap-2">
          <div className="w-5 h-5 rounded-md bg-accent-primary/10 border border-accent-primary/30 flex items-center justify-center text-accent-primary">
            <Terminal className="w-3 h-3" />
          </div>
          <span className="font-mono font-bold tracking-wider text-fg-primary text-xs">
            AQRO
          </span>
        </div>

        <div className="h-3.5 w-px bg-border-muted" />

        {/* Project Selector Dropdown */}
        <div className="relative" ref={menuRef}>
          <button
            onClick={() => setIsProjectMenuOpen(!isProjectMenuOpen)}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-bg-card border border-border-subtle hover:border-border-muted hover:bg-bg-hover text-fg-secondary hover:text-fg-primary text-[11px] font-mono transition-all max-w-[240px]"
            title={`Active Directory: ${activeCwd || 'None'}`}
          >
            <Folder className="w-3.5 h-3.5 text-accent-primary flex-shrink-0" />
            <span className="truncate">{folderName}</span>
            <ChevronDown className="w-3 h-3 text-fg-dim ml-0.5" />
          </button>

          {isProjectMenuOpen && (
            <div className="absolute left-0 top-full mt-1.5 w-64 bg-bg-surface border border-border-muted rounded-lg shadow-modal p-1.5 z-50 space-y-1 animate-slide-up">
              <div className="px-2 py-1 text-[10px] font-mono text-fg-dim uppercase tracking-wider border-b border-border-subtle">
                Project Options
              </div>

              <button
                onClick={() => {
                  setIsProjectMenuOpen(false);
                  onOpenNewProject();
                }}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md hover:bg-bg-card text-left text-xs text-fg-primary transition-colors"
              >
                <FolderPlus className="w-3.5 h-3.5 text-accent-primary" />
                <div className="min-w-0">
                  <div className="font-medium">New Project in New Dir...</div>
                  <div className="text-[10px] text-fg-dim font-sans">Scaffold starter app</div>
                </div>
              </button>

              <button
                onClick={() => {
                  setIsProjectMenuOpen(false);
                  onOpenProjectFolder();
                }}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md hover:bg-bg-card text-left text-xs text-fg-primary transition-colors"
              >
                <Folder className="w-3.5 h-3.5 text-accent-amber" />
                <div className="min-w-0">
                  <div className="font-medium">Open Existing Folder...</div>
                  <div className="text-[10px] text-fg-dim font-sans">Browse local directory</div>
                </div>
              </button>

              {activeCwd && (
                <div className="px-2 py-1 border-t border-border-subtle text-[10px] font-mono text-fg-dim truncate">
                  {activeCwd}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Quick New Project Button */}
        <button
          onClick={() => onOpenNewProject()}
          className="hidden sm:flex items-center gap-1 px-2 py-0.5 rounded-md bg-bg-card hover:bg-bg-hover border border-border-subtle text-fg-muted hover:text-fg-primary text-[11px] font-mono transition-colors"
          title="Create New Project in New Directory"
        >
          <FolderPlus className="w-3 h-3 text-accent-primary" />
          <span>New Project</span>
        </button>
      </div>

      {/* Center: Command Palette Omni-Search Trigger */}
      <button
        onClick={() => onOpenCommandPalette()}
        className="flex items-center justify-between w-72 max-w-sm px-2.5 py-1 rounded-md bg-bg-card border border-border-subtle hover:border-border-muted hover:bg-bg-hover text-fg-muted hover:text-fg-secondary transition-all shadow-sm"
      >
        <div className="flex items-center gap-2">
          <Search className="w-3.5 h-3.5 text-fg-dim" />
          <span className="text-[11px]">Command Palette or Agent...</span>
        </div>
        <kbd className="px-1.5 py-0.2 rounded bg-bg-surface border border-border-muted text-[10px] font-mono text-fg-dim">
          Ctrl+K
        </kbd>
      </button>

      {/* Right: Quick Tools & Toggles */}
      <div className="flex items-center gap-1.5">
        {/* New Pane Launcher */}
        <button
          onClick={() => onOpenLauncher()}
          className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-accent-primary/15 hover:bg-accent-primary/25 border border-accent-primary/30 hover:border-accent-primary/50 text-accent-primary text-[11px] font-mono font-medium transition-all"
          title="New Agent Session (Alt+N)"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>New Pane</span>
          <span className="text-[9px] opacity-60 ml-0.5">Alt+N</span>
        </button>

        <div className="h-3.5 w-px bg-border-muted mx-0.5" />

        {/* Git Status Pill */}
        <button
          onClick={() => onToggleGit()}
          className={`flex items-center gap-1.5 px-2 py-1 rounded-md border text-[11px] font-mono transition-all ${
            isGitOpen
              ? 'bg-accent-primary/15 border-accent-primary/40 text-accent-primary'
              : 'bg-bg-card border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary'
          }`}
          title="Toggle Git Drawer (Alt+G)"
        >
          <GitBranch className="w-3 h-3 text-accent-primary" />
          <span>{branchName}</span>
          {(stagedCount > 0 || unstagedCount > 0) && (
            <span className="text-[10px] text-accent-amber font-mono font-bold ml-0.5">
              +{stagedCount} ~{unstagedCount}
            </span>
          )}
        </button>

        {/* Layout Equalize & Rotate Quick Actions */}
        <button
          onClick={() => onEqualizeSplits()}
          className="p-1.5 rounded-md bg-bg-card border border-border-subtle text-fg-secondary hover:text-accent-primary hover:border-border-muted transition-colors"
          title="Equalize Pane Splits (Alt+E)"
        >
          <Columns className="w-3.5 h-3.5" />
        </button>

        <button
          onClick={() => onRotateLayout()}
          className="p-1.5 rounded-md bg-bg-card border border-border-subtle text-fg-secondary hover:text-accent-primary hover:border-border-muted transition-colors"
          title="Rotate Split Direction (Alt+R)"
        >
          <RotateCw className="w-3.5 h-3.5" />
        </button>

        {/* Multi-Cast Broadcast Input Trigger */}
        <button
          onClick={() => onOpenBroadcast()}
          className="p-1.5 rounded-md bg-bg-card border border-border-subtle text-fg-secondary hover:text-accent-primary hover:border-border-muted transition-colors"
          title="Broadcast Input to Panes (Ctrl+Shift+B)"
        >
          <Radio className="w-3.5 h-3.5" />
        </button>

        {/* Scratchpad Button */}
        <button
          onClick={() => onToggleScratchpad()}
          className={`flex items-center gap-1.5 px-2 py-1 rounded-md border text-[11px] font-mono transition-all ${
            isScratchpadOpen
              ? 'bg-accent-primary/15 border-accent-primary/40 text-accent-primary font-semibold'
              : 'bg-bg-card border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary'
          }`}
          title="Inter-Agent Scratchpad & Prompts (Alt+C)"
        >
          <FileEdit className="w-3 h-3 text-accent-primary" />
          <span>Scratchpad</span>
        </button>

        {/* Skills Library Button */}
        <button
          onClick={() => onToggleSkills()}
          className={`flex items-center gap-1.5 px-2 py-1 rounded-md border text-[11px] font-mono transition-all ${
            isSkillsOpen
              ? 'bg-accent-success/15 border-accent-success/40 text-accent-success'
              : 'bg-bg-card border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary'
          }`}
          title="Shared Skills Library (Alt+S)"
        >
          <BookOpen className="w-3 h-3 text-accent-success" />
          <span>Skills</span>
          {skillsCount > 0 && (
            <span className="px-1 rounded bg-bg-surface text-[10px] text-fg-muted font-mono">
              {skillsCount}
            </span>
          )}
        </button>

        {/* Profiles Button */}
        <button
          onClick={() => onToggleProfiles()}
          className={`flex items-center gap-1.5 px-2 py-1 rounded-md border text-[11px] font-mono transition-all ${
            isProfilesOpen
              ? 'bg-accent-secondary/15 border-accent-secondary/40 text-accent-secondary'
              : 'bg-bg-card border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary'
          }`}
          title="Multi-Account Profiles (Alt+P)"
        >
          <Users className="w-3 h-3 text-accent-secondary" />
          <span>Profiles</span>
          {profilesCount > 0 && (
            <span className="px-1 rounded bg-bg-surface text-[10px] text-fg-muted font-mono">
              {profilesCount}
            </span>
          )}
        </button>

        {/* Shortcuts Help */}
        <button
          onClick={() => onOpenShortcuts()}
          className="p-1.5 rounded-md bg-bg-card border border-border-subtle text-fg-muted hover:text-fg-primary hover:border-border-muted transition-colors"
          title="Keyboard Shortcuts (?)"
        >
          <HelpCircle className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
};
