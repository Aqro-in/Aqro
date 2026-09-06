import React from 'react';
import { X, Keyboard, Layout, Terminal, Layers } from 'lucide-react';

interface KeyboardShortcutsModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export const KeyboardShortcutsModal: React.FC<KeyboardShortcutsModalProps> = ({
  isOpen,
  onClose,
}) => {
  if (!isOpen) return null;

  const sections = [
    {
      title: 'Tiling, Moving & Snapping',
      icon: <Layout className="w-3.5 h-3.5 text-accent-primary" />,
      shortcuts: [
        { keys: ['Drag Header'], desc: 'Drag to move & snap into places (edges, halves, swap)' },
        { keys: ['Alt', 'Shift', '← / →'], desc: 'Move / Swap active window left or right' },
        { keys: ['Alt', 'Shift', '↑ / ↓'], desc: 'Move / Swap active window up or down' },
        { keys: ['Alt', 'E'], desc: 'Equalize all pane splits to 50/50 ratio' },
        { keys: ['Alt', 'R'], desc: 'Rotate split layout direction (Horizontal <-> Vertical)' },
        { keys: ['Alt', 'F'], desc: 'Toggle floating detached window mode' },
        { keys: ['Alt', 'Shift', 'H'], desc: 'Split focused pane horizontally (right)' },
        { keys: ['Alt', 'Shift', 'V'], desc: 'Split focused pane vertically (down)' },
        { keys: ['Alt', 'H / J / K / L'], desc: 'Navigate focus to neighboring pane' },
        { keys: ['Alt', 'M'], desc: 'Toggle maximize / restore pane' },
        { keys: ['Alt', 'W'], desc: 'Close active terminal pane' },
      ],
    },
    {
      title: 'Projects & Workspaces',
      icon: <Layers className="w-3.5 h-3.5 text-accent-secondary" />,
      shortcuts: [
        { keys: ['Ctrl', 'B'], desc: 'Toggle left project manager sidebar' },
        { keys: ['Alt', 'O'], desc: 'Create new project in new directory (Scaffolding)' },
        { keys: ['Ctrl', 'O'], desc: 'Open existing project folder on disk' },
        { keys: ['Alt', '1..9'], desc: 'Switch directly to workspace N' },
        { keys: ['Ctrl', 'Shift', 'N'], desc: 'Create new tab workspace' },
        { keys: ['Double Click Tab'], desc: 'Inline rename workspace tab' },
      ],
    },
    {
      title: 'Omni-Tools & Agent Multi-Cast',
      icon: <Terminal className="w-3.5 h-3.5 text-accent-success" />,
      shortcuts: [
        { keys: ['Ctrl', 'K'], desc: 'Open Command Palette' },
        { keys: ['Ctrl', 'Shift', 'B'], desc: 'Multi-Cast broadcast input to all panes' },
        { keys: ['Alt', 'C'], desc: 'Toggle Shared Scratchpad & Prompt Vault' },
        { keys: ['Ctrl', 'F'], desc: 'Find / search within active terminal' },
        { keys: ['Alt', 'N'], desc: 'Open agent session launcher' },
        { keys: ['Alt', 'G'], desc: 'Toggle Git Source Control drawer' },
        { keys: ['Alt', 'S'], desc: 'Toggle Shared Skill Library' },
        { keys: ['Alt', 'P'], desc: 'Toggle Multi-Account Profile manager' },
        { keys: ['?'], desc: 'Open this keyboard cheat sheet' },
      ],
    },
  ];

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-bg-surface border border-border-muted rounded-xl w-full max-w-xl shadow-modal overflow-hidden flex flex-col font-sans animate-slide-up"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <Keyboard className="w-4 h-4 text-accent-primary" />
            <h3 className="text-xs font-semibold text-fg-primary font-mono">
              Keyboard Shortcuts Reference
            </h3>
          </div>
          <button
            onClick={onClose}
            className="p-1 text-fg-muted hover:text-fg-primary rounded hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Shortcuts Grid */}
        <div className="p-5 space-y-4 overflow-y-auto max-h-[70vh]">
          {sections.map((sec) => (
            <div key={sec.title} className="space-y-1.5">
              <div className="flex items-center gap-1.5 text-xs font-mono font-semibold text-fg-primary">
                {sec.icon}
                <span>{sec.title}</span>
              </div>
              <div className="space-y-1">
                {sec.shortcuts.map((sc, i) => (
                  <div
                    key={i}
                    className="flex items-center justify-between p-2 rounded-md bg-bg-card border border-border-subtle text-xs"
                  >
                    <span className="text-fg-secondary">{sc.desc}</span>
                    <div className="flex items-center gap-1">
                      {sc.keys.map((k) => (
                        <kbd
                          key={k}
                          className="px-1.5 py-0.5 rounded bg-bg-base border border-border-muted text-fg-primary text-[10px] font-mono shadow-sm"
                        >
                          {k}
                        </kbd>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
};
