import React, { useState } from 'react';
import {
  Folder,
  FolderPlus,
  ChevronLeft,
  ChevronRight,
  Search,
  ExternalLink,
  Trash2,
  Plus,
  Terminal,
  Sparkles,
  GitBranch,
  Layers,
} from 'lucide-react';
import { Project, AgentType } from '../types';

interface ProjectSidebarProps {
  projects: Project[];
  activeCwd: string | null;
  isCollapsed: boolean;
  onToggleCollapse: () => void;
  onSelectProject: (project: Project) => void;
  onOpenNewProject: () => void;
  onOpenProjectFolder: () => void;
  onDeleteProject: (projectId: string) => void;
  onRevealProject: (projectPath: string) => void;
}

export const ProjectSidebar: React.FC<ProjectSidebarProps> = ({
  projects,
  activeCwd,
  isCollapsed,
  onToggleCollapse,
  onSelectProject,
  onOpenNewProject,
  onOpenProjectFolder,
  onDeleteProject,
  onRevealProject,
}) => {
  const [filterQuery, setFilterQuery] = useState('');

  const normalize = (p: string) => p.replace(/[\\/]+$/, '').toLowerCase();
  const currentNormalized = activeCwd ? normalize(activeCwd) : '';

  const filteredProjects = projects.filter((p) => {
    if (!filterQuery.trim()) return true;
    const q = filterQuery.toLowerCase();
    return p.name.toLowerCase().includes(q) || p.path.toLowerCase().includes(q);
  });

  const getAgentBadge = (agent?: AgentType) => {
    switch (agent) {
      case 'agy':
        return <span className="text-[9px] font-mono font-bold px-1 rounded bg-accent-primary/15 text-accent-primary border border-accent-primary/30">AGY</span>;
      case 'claude':
        return <span className="text-[9px] font-mono font-bold px-1 rounded bg-accent-amber/15 text-accent-amber border border-accent-amber/30">CLAUDE</span>;
      case 'opencode':
        return <span className="text-[9px] font-mono font-bold px-1 rounded bg-accent-secondary/15 text-accent-secondary border border-accent-secondary/30">OPEN</span>;
      case 'hermes':
        return <span className="text-[9px] font-mono font-bold px-1 rounded bg-accent-success/15 text-accent-success border border-accent-success/30">HERMES</span>;
      default:
        return <span className="text-[9px] font-mono font-bold px-1 rounded bg-bg-surface text-fg-muted border border-border-subtle">SHELL</span>;
    }
  };

  if (isCollapsed) {
    return (
      <aside className="w-13 flex-shrink-0 bg-bg-surface border-r border-border-subtle flex flex-col items-center py-2 select-none z-20">
        {/* Toggle Expand Button */}
        <button
          onClick={onToggleCollapse}
          className="w-8 h-8 rounded-lg flex items-center justify-center text-fg-muted hover:text-fg-primary hover:bg-bg-hover transition-colors mb-3"
          title="Expand Project Manager (Ctrl+B)"
        >
          <ChevronRight className="w-4 h-4" />
        </button>

        <div className="w-6 h-px bg-border-subtle mb-3" />

        {/* Project Icons Rail */}
        <div className="flex-1 w-full flex flex-col items-center gap-1.5 overflow-y-auto overflow-x-hidden px-1">
          {projects.map((proj) => {
            const isActive = currentNormalized === normalize(proj.path);
            const initial = proj.name.charAt(0).toUpperCase();

            return (
              <button
                key={proj.id}
                onClick={() => onSelectProject(proj)}
                className={`relative group w-9 h-9 rounded-lg flex items-center justify-center text-xs font-mono font-bold transition-all ${
                  isActive
                    ? 'bg-accent-primary/20 border border-accent-primary text-accent-primary shadow-sm'
                    : 'bg-bg-card border border-border-subtle text-fg-secondary hover:border-border-muted hover:text-fg-primary hover:bg-bg-hover'
                }`}
                title={`${proj.name}\n${proj.path}`}
              >
                {/* Active Indicator Bar */}
                {isActive && (
                  <div className="absolute -left-1 w-1 h-5 rounded-r bg-accent-primary" />
                )}
                <span>{initial}</span>
              </button>
            );
          })}
        </div>

        <div className="w-6 h-px bg-border-subtle my-2" />

        {/* Quick Add Buttons */}
        <div className="flex flex-col gap-1">
          <button
            onClick={onOpenNewProject}
            className="w-8 h-8 rounded-lg flex items-center justify-center bg-accent-primary/10 hover:bg-accent-primary/20 border border-accent-primary/30 text-accent-primary transition-colors"
            title="Create New Project in New Dir (Alt+O)"
          >
            <FolderPlus className="w-3.5 h-3.5" />
          </button>

          <button
            onClick={onOpenProjectFolder}
            className="w-8 h-8 rounded-lg flex items-center justify-center text-fg-muted hover:text-fg-primary hover:bg-bg-hover transition-colors"
            title="Open Existing Folder (Ctrl+O)"
          >
            <Folder className="w-3.5 h-3.5" />
          </button>
        </div>
      </aside>
    );
  }

  return (
    <aside className="w-60 flex-shrink-0 bg-bg-surface border-r border-border-subtle flex flex-col select-none z-20 overflow-hidden font-sans">
      {/* Header */}
      <div className="flex items-center justify-between px-3 h-10 border-b border-border-subtle bg-bg-card">
        <div className="flex items-center gap-1.5 min-w-0">
          <Layers className="w-3.5 h-3.5 text-accent-primary flex-shrink-0" />
          <span className="text-xs font-mono font-semibold text-fg-primary truncate">
            Projects
          </span>
          <span className="px-1.5 py-0.2 rounded bg-bg-base text-[10px] font-mono text-fg-dim">
            {projects.length}
          </span>
        </div>

        <div className="flex items-center gap-0.5">
          <button
            onClick={onOpenNewProject}
            className="p-1 rounded text-fg-muted hover:text-accent-primary hover:bg-bg-hover transition-colors"
            title="New Project in New Dir (Alt+O)"
          >
            <FolderPlus className="w-3.5 h-3.5" />
          </button>
          <button
            onClick={onOpenProjectFolder}
            className="p-1 rounded text-fg-muted hover:text-fg-primary hover:bg-bg-hover transition-colors"
            title="Open Folder on Disk (Ctrl+O)"
          >
            <Folder className="w-3.5 h-3.5" />
          </button>
          <button
            onClick={onToggleCollapse}
            className="p-1 rounded text-fg-muted hover:text-fg-primary hover:bg-bg-hover transition-colors"
            title="Collapse Sidebar (Ctrl+B)"
          >
            <ChevronLeft className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Filter search if > 3 projects */}
      {projects.length > 3 && (
        <div className="p-2 border-b border-border-subtle bg-bg-surface">
          <div className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-bg-card border border-border-subtle text-xs">
            <Search className="w-3 h-3 text-fg-dim" />
            <input
              type="text"
              value={filterQuery}
              onChange={(e) => setFilterQuery(e.target.value)}
              placeholder="Filter projects..."
              className="w-full bg-transparent text-xs font-mono text-fg-primary placeholder:text-fg-dim focus:outline-none"
            />
          </div>
        </div>
      )}

      {/* Project List */}
      <div className="flex-1 overflow-y-auto p-1.5 space-y-1">
        {filteredProjects.length === 0 ? (
          <div className="p-4 text-center text-xs text-fg-dim font-mono">
            No projects found
          </div>
        ) : (
          filteredProjects.map((proj) => {
            const isActive = currentNormalized === normalize(proj.path);
            const parentDir = proj.path.split(/[\\/]/).slice(0, -1).join('/') || '';

            return (
              <div
                key={proj.id}
                onClick={() => onSelectProject(proj)}
                className={`group relative flex items-start gap-2.5 p-2 rounded-lg cursor-pointer border transition-all ${
                  isActive
                    ? 'bg-bg-card border-accent-primary/60 text-fg-primary shadow-sm'
                    : 'bg-transparent border-transparent hover:bg-bg-card/70 hover:border-border-subtle text-fg-secondary hover:text-fg-primary'
                }`}
              >
                {/* Active Indicator Bar */}
                {isActive && (
                  <div className="absolute left-0 top-2 bottom-2 w-0.5 rounded bg-accent-primary" />
                )}

                <div className={`p-1.5 rounded-md mt-0.5 flex-shrink-0 ${
                  isActive ? 'bg-accent-primary/15 text-accent-primary' : 'bg-bg-card text-fg-muted group-hover:text-fg-secondary'
                }`}>
                  <Folder className="w-3.5 h-3.5" />
                </div>

                <div className="flex-1 min-w-0">
                  <div className="flex items-center justify-between gap-1">
                    <span className={`text-xs font-mono font-medium truncate ${
                      isActive ? 'text-accent-primary font-bold' : 'text-fg-primary'
                    }`}>
                      {proj.name}
                    </span>
                    {getAgentBadge(proj.defaultAgent)}
                  </div>

                  <div className="text-[10px] text-fg-dim font-mono truncate" title={proj.path}>
                    {parentDir ? `.../${proj.path.split(/[\\/]/).pop()}` : proj.path}
                  </div>
                </div>

                {/* Hover Quick Actions */}
                <div
                  onClick={(e) => e.stopPropagation()}
                  className="opacity-0 group-hover:opacity-100 flex items-center gap-0.5 transition-opacity"
                >
                  <button
                    onClick={() => onRevealProject(proj.path)}
                    className="p-1 rounded text-fg-dim hover:text-fg-primary hover:bg-bg-hover transition-colors"
                    title="Open in File Explorer"
                  >
                    <ExternalLink className="w-3 h-3" />
                  </button>
                  {projects.length > 1 && (
                    <button
                      onClick={() => onDeleteProject(proj.id)}
                      className="p-1 rounded text-fg-dim hover:text-accent-error hover:bg-bg-hover transition-colors"
                      title="Remove project from sidebar"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  )}
                </div>
              </div>
            );
          })
        )}
      </div>

      {/* Footer Actions */}
      <div className="p-2 border-t border-border-subtle bg-bg-card space-y-1">
        <button
          onClick={onOpenNewProject}
          className="w-full flex items-center justify-center gap-1.5 py-1.5 px-2 rounded-md bg-accent-primary/10 hover:bg-accent-primary/20 border border-accent-primary/30 text-accent-primary text-xs font-mono font-medium transition-all"
        >
          <FolderPlus className="w-3.5 h-3.5" />
          <span>New Project (Alt+O)</span>
        </button>

        <button
          onClick={onOpenProjectFolder}
          className="w-full flex items-center justify-center gap-1.5 py-1 px-2 rounded-md hover:bg-bg-hover text-fg-muted hover:text-fg-primary text-[11px] font-mono transition-colors"
        >
          <Folder className="w-3 h-3" />
          <span>Open Folder (Ctrl+O)</span>
        </button>
      </div>
    </aside>
  );
};
