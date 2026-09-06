import React, { useState, useEffect, useRef } from 'react';
import {
  Search,
  Terminal,
  Sparkles,
  Columns,
  Rows,
  Maximize2,
  GitBranch,
  BookOpen,
  Users,
  Plus,
  HelpCircle,
  X,
} from 'lucide-react';
import { AgentType } from '../types';

interface CommandItem {
  id: string;
  title: string;
  category: 'Agents' | 'Tiling' | 'Git' | 'Workspaces' | 'Tools';
  icon: React.ReactNode;
  shortcut?: string;
  action: () => void;
}

interface CommandPaletteProps {
  isOpen: boolean;
  onClose: () => void;
  onQuickLaunch: (agent: AgentType) => void;
  onOpenLauncher: () => void;
  onOpenNewProject: () => void;
  onOpenProjectFolder: () => void;
  onSplitHorizontal: () => void;
  onSplitVertical: () => void;
  onToggleMaximize: () => void;
  onMoveLeft?: () => void;
  onMoveRight?: () => void;
  onMoveUp?: () => void;
  onMoveDown?: () => void;
  onToggleFloating?: () => void;
  onEqualizeSplits?: () => void;
  onRotateLayout?: () => void;
  onToggleScratchpad?: () => void;
  onOpenBroadcast?: () => void;
  onToggleGit: () => void;
  onToggleSkills: () => void;
  onToggleProfiles: () => void;
  onNewWorkspace: () => void;
  onOpenShortcuts: () => void;
}

export const CommandPalette: React.FC<CommandPaletteProps> = ({
  isOpen,
  onClose,
  onQuickLaunch,
  onOpenLauncher,
  onOpenNewProject,
  onOpenProjectFolder,
  onSplitHorizontal,
  onSplitVertical,
  onToggleMaximize,
  onMoveLeft,
  onMoveRight,
  onMoveUp,
  onMoveDown,
  onToggleFloating,
  onEqualizeSplits,
  onRotateLayout,
  onToggleScratchpad,
  onOpenBroadcast,
  onToggleGit,
  onToggleSkills,
  onToggleProfiles,
  onNewWorkspace,
  onOpenShortcuts,
}) => {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const commands: CommandItem[] = [
    {
      id: 'launch-agy',
      title: 'Spawn Antigravity CLI Session',
      category: 'Agents',
      icon: <Sparkles className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+N',
      action: () => onQuickLaunch('agy'),
    },
    {
      id: 'launch-claude',
      title: 'Spawn Claude Code Session',
      category: 'Agents',
      icon: <Terminal className="w-4 h-4 text-accent-amber" />,
      action: () => onQuickLaunch('claude'),
    },
    {
      id: 'launch-opencode',
      title: 'Spawn OpenCode Assistant Session',
      category: 'Agents',
      icon: <Terminal className="w-4 h-4 text-accent-secondary" />,
      action: () => onQuickLaunch('opencode'),
    },
    {
      id: 'launch-hermes',
      title: 'Spawn Hermes Agent Session',
      category: 'Agents',
      icon: <Terminal className="w-4 h-4 text-accent-success" />,
      action: () => onQuickLaunch('hermes'),
    },
    {
      id: 'open-launcher-custom',
      title: 'Open Advanced Session Launcher...',
      category: 'Agents',
      icon: <Plus className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+N',
      action: () => onOpenLauncher(),
    },
    {
      id: 'move-left',
      title: 'Move / Snap Window Left',
      category: 'Tiling',
      icon: <Columns className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+Shift+←',
      action: () => onMoveLeft?.(),
    },
    {
      id: 'move-right',
      title: 'Move / Snap Window Right',
      category: 'Tiling',
      icon: <Columns className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+Shift+→',
      action: () => onMoveRight?.(),
    },
    {
      id: 'move-up',
      title: 'Move / Snap Window Up',
      category: 'Tiling',
      icon: <Rows className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+Shift+↑',
      action: () => onMoveUp?.(),
    },
    {
      id: 'move-down',
      title: 'Move / Snap Window Down',
      category: 'Tiling',
      icon: <Rows className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+Shift+↓',
      action: () => onMoveDown?.(),
    },
    {
      id: 'toggle-floating',
      title: 'Toggle Floating Window Mode',
      category: 'Tiling',
      icon: <Maximize2 className="w-4 h-4 text-accent-secondary" />,
      shortcut: 'Alt+F',
      action: () => onToggleFloating?.(),
    },
    {
      id: 'split-horizontal',
      title: 'Split Pane Right (Horizontal)',
      category: 'Tiling',
      icon: <Columns className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+Shift+H',
      action: () => onSplitHorizontal(),
    },
    {
      id: 'split-vertical',
      title: 'Split Pane Down (Vertical)',
      category: 'Tiling',
      icon: <Rows className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+Shift+V',
      action: () => onSplitVertical(),
    },
    {
      id: 'toggle-maximize',
      title: 'Toggle Maximize Current Pane',
      category: 'Tiling',
      icon: <Maximize2 className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+M',
      action: () => onToggleMaximize(),
    },
    {
      id: 'equalize-splits',
      title: 'Equalize All Pane Splits (50/50)',
      category: 'Tiling',
      icon: <Columns className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+E',
      action: () => onEqualizeSplits?.(),
    },
    {
      id: 'rotate-layout',
      title: 'Rotate Split Layout Direction (H <-> V)',
      category: 'Tiling',
      icon: <Rows className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+R',
      action: () => onRotateLayout?.(),
    },
    {
      id: 'broadcast-command',
      title: 'Multi-Cast Broadcast Input to Panes',
      category: 'Agents',
      icon: <Terminal className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Ctrl+Shift+B',
      action: () => onOpenBroadcast?.(),
    },
    {
      id: 'toggle-scratchpad',
      title: 'Toggle Shared Scratchpad & Prompt Vault',
      category: 'Tools',
      icon: <BookOpen className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+C',
      action: () => onToggleScratchpad?.(),
    },
    {
      id: 'new-project',
      title: 'Create New Project in New Directory...',
      category: 'Workspaces',
      icon: <Plus className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+O',
      action: () => onOpenNewProject(),
    },
    {
      id: 'open-project-folder',
      title: 'Open Existing Project Folder on Disk...',
      category: 'Workspaces',
      icon: <Terminal className="w-4 h-4 text-accent-amber" />,
      shortcut: 'Ctrl+O',
      action: () => onOpenProjectFolder(),
    },
    {
      id: 'new-workspace',
      title: 'Create New Tab Workspace',
      category: 'Workspaces',
      icon: <Plus className="w-4 h-4 text-accent-secondary" />,
      shortcut: 'Ctrl+Shift+N',
      action: () => onNewWorkspace(),
    },
    {
      id: 'toggle-git',
      title: 'Toggle Git Source Control Drawer',
      category: 'Git',
      icon: <GitBranch className="w-4 h-4 text-accent-primary" />,
      shortcut: 'Alt+G',
      action: () => onToggleGit(),
    },
    {
      id: 'toggle-skills',
      title: 'Open Shared Skill Library',
      category: 'Tools',
      icon: <BookOpen className="w-4 h-4 text-accent-success" />,
      shortcut: 'Alt+S',
      action: () => onToggleSkills(),
    },
    {
      id: 'toggle-profiles',
      title: 'Manage Multi-Account Profiles',
      category: 'Tools',
      icon: <Users className="w-4 h-4 text-accent-secondary" />,
      shortcut: 'Alt+P',
      action: () => onToggleProfiles(),
    },
    {
      id: 'open-shortcuts',
      title: 'Show Keyboard Cheat Sheet',
      category: 'Tools',
      icon: <HelpCircle className="w-4 h-4 text-fg-muted" />,
      shortcut: '?',
      action: () => onOpenShortcuts(),
    },
  ];

  const filteredCommands = commands.filter(
    (c) =>
      c.title.toLowerCase().includes(query.toLowerCase()) ||
      c.category.toLowerCase().includes(query.toLowerCase())
  );

  useEffect(() => {
    if (isOpen) {
      setQuery('');
      setSelectedIndex(0);
      setTimeout(() => inputRef.current?.focus(), 20);
    }
  }, [isOpen]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      onClose();
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setSelectedIndex((prev) => (prev + 1) % Math.max(1, filteredCommands.length));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setSelectedIndex((prev) => (prev - 1 + filteredCommands.length) % Math.max(1, filteredCommands.length));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (filteredCommands[selectedIndex]) {
        filteredCommands[selectedIndex].action();
        onClose();
      }
    }
  };

  if (!isOpen) return null;

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-start justify-center pt-20 bg-black/60 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-xl bg-bg-surface border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col font-sans animate-slide-up"
      >
        {/* Search Input Bar */}
        <div className="flex items-center gap-3 px-4 h-12 border-b border-border-subtle bg-bg-card">
          <Search className="w-4 h-4 text-fg-dim flex-shrink-0" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder="Type a command or search action..."
            className="w-full bg-transparent text-xs text-fg-primary placeholder-fg-dim focus:outline-none font-sans"
          />
          <kbd className="px-1.5 py-0.5 rounded bg-bg-surface border border-border-muted text-[10px] font-mono text-fg-dim">
            ESC
          </kbd>
        </div>

        {/* Command List */}
        <div className="max-h-80 overflow-y-auto p-1.5 space-y-0.5">
          {filteredCommands.length === 0 ? (
            <div className="py-8 text-center text-xs text-fg-dim">No matching commands found</div>
          ) : (
            filteredCommands.map((cmd, idx) => {
              const isSelected = idx === selectedIndex;
              return (
                <div
                  key={cmd.id}
                  onClick={() => {
                    cmd.action();
                    onClose();
                  }}
                  onMouseEnter={() => setSelectedIndex(idx)}
                  className={`flex items-center justify-between px-3 py-2 rounded-lg text-xs cursor-pointer transition-all duration-75 ${
                    isSelected
                      ? 'bg-bg-hover text-fg-primary border border-border-muted'
                      : 'text-fg-secondary hover:bg-bg-card border border-transparent'
                  }`}
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <div className="p-1 rounded bg-bg-card text-fg-secondary flex-shrink-0">
                      {cmd.icon}
                    </div>
                    <span className="font-medium truncate">{cmd.title}</span>
                  </div>

                  <div className="flex items-center gap-2 flex-shrink-0 ml-2">
                    <span className="text-[10px] text-fg-dim font-mono">{cmd.category}</span>
                    {cmd.shortcut && (
                      <kbd className="px-1.5 py-0.5 rounded bg-bg-card border border-border-subtle text-[10px] font-mono text-fg-muted">
                        {cmd.shortcut}
                      </kbd>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
};
