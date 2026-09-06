import React, { useState, useEffect } from 'react';
import {
  X,
  Radio,
  Send,
  CheckSquare,
  Square,
  Terminal,
  Sparkles,
  Cpu,
  Layers,
} from 'lucide-react';
import { PaneState, AgentType } from '../types';

interface BroadcastModalProps {
  isOpen: boolean;
  onClose: () => void;
  panes: Record<string, PaneState>;
  onBroadcast: (targetPaneIds: string[], command: string) => void;
}

const QUICK_COMMANDS = [
  'git status',
  'git diff',
  'npm test',
  'npm run build',
  'clear',
];

export const BroadcastModal: React.FC<BroadcastModalProps> = ({
  isOpen,
  onClose,
  panes,
  onBroadcast,
}) => {
  const paneList = Object.values(panes);
  const [selectedPaneIds, setSelectedPaneIds] = useState<string[]>([]);
  const [command, setCommand] = useState<string>('');
  const [appendEnter, setAppendEnter] = useState<boolean>(true);

  useEffect(() => {
    if (isOpen) {
      // By default select all active panes
      setSelectedPaneIds(paneList.map((p) => p.id));
      setCommand('');
    }
  }, [isOpen, panes]);

  if (!isOpen) return null;

  const togglePane = (id: string) => {
    if (selectedPaneIds.includes(id)) {
      setSelectedPaneIds(selectedPaneIds.filter((p) => p !== id));
    } else {
      setSelectedPaneIds([...selectedPaneIds, id]);
    }
  };

  const selectAll = () => {
    if (selectedPaneIds.length === paneList.length) {
      setSelectedPaneIds([]);
    } else {
      setSelectedPaneIds(paneList.map((p) => p.id));
    }
  };

  const selectByAgent = (agent: AgentType) => {
    const matching = paneList.filter((p) => p.agent === agent).map((p) => p.id);
    const allSelected = matching.every((id) => selectedPaneIds.includes(id));
    if (allSelected) {
      setSelectedPaneIds(selectedPaneIds.filter((id) => !matching.includes(id)));
    } else {
      setSelectedPaneIds(Array.from(new Set([...selectedPaneIds, ...matching])));
    }
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!command.trim() || selectedPaneIds.length === 0) return;

    const finalPayload = appendEnter ? `${command}\r` : command;
    onBroadcast(selectedPaneIds, finalPayload);
    onClose();
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4 animate-fade-in"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg bg-bg-surface border border-border-muted rounded-xl shadow-modal overflow-hidden flex flex-col font-sans animate-slide-up"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 h-12 border-b border-border-subtle bg-bg-card">
          <div className="flex items-center gap-2">
            <Radio className="w-4 h-4 text-accent-primary" />
            <h3 className="text-xs font-semibold text-fg-primary font-mono">
              Multi-Cast Broadcast Input
            </h3>
          </div>
          <button
            onClick={onClose}
            className="p-1 text-fg-muted hover:text-fg-primary rounded hover:bg-bg-hover transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <form onSubmit={handleSubmit} className="p-5 space-y-4 text-xs">
          {/* Target Panes Selection */}
          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-mono text-fg-secondary">
                Select Target Terminal Panes ({selectedPaneIds.length}/{paneList.length})
              </span>
              <button
                type="button"
                onClick={selectAll}
                className="text-[11px] font-mono text-accent-primary hover:underline"
              >
                {selectedPaneIds.length === paneList.length ? 'Deselect All' : 'Select All'}
              </button>
            </div>

            {/* Quick Agent Type Filter Chips */}
            <div className="flex items-center gap-1.5 flex-wrap">
              {(['agy', 'claude', 'opencode', 'hermes'] as AgentType[]).map((agent) => {
                const count = paneList.filter((p) => p.agent === agent).length;
                if (count === 0) return null;
                const isSelected = paneList
                  .filter((p) => p.agent === agent)
                  .every((p) => selectedPaneIds.includes(p.id));

                return (
                  <button
                    type="button"
                    key={agent}
                    onClick={() => selectByAgent(agent)}
                    className={`px-2 py-0.5 rounded text-[10px] font-mono uppercase transition-all border ${
                      isSelected
                        ? 'bg-accent-primary/15 text-accent-primary border-accent-primary/40 font-bold'
                        : 'bg-bg-card text-fg-muted border-border-subtle hover:text-fg-primary'
                    }`}
                  >
                    {agent} ({count})
                  </button>
                );
              })}
            </div>

            {/* Pane List */}
            <div className="max-h-36 overflow-y-auto space-y-1 p-1 bg-bg-base rounded-lg border border-border-subtle">
              {paneList.length === 0 ? (
                <div className="p-3 text-center text-xs text-fg-dim font-mono">
                  No active panes in this workspace
                </div>
              ) : (
                paneList.map((pane) => {
                  const isChecked = selectedPaneIds.includes(pane.id);
                  const shortCwd = pane.cwd
                    ? pane.cwd.split(/[\\/]/).filter(Boolean).slice(-2).join('/')
                    : '~';

                  return (
                    <div
                      key={pane.id}
                      onClick={() => togglePane(pane.id)}
                      className={`flex items-center justify-between p-2 rounded cursor-pointer border transition-all ${
                        isChecked
                          ? 'bg-bg-card border-accent-primary/40 text-fg-primary'
                          : 'bg-transparent border-transparent text-fg-muted hover:bg-bg-card/50'
                      }`}
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        {isChecked ? (
                          <CheckSquare className="w-3.5 h-3.5 text-accent-primary flex-shrink-0" />
                        ) : (
                          <Square className="w-3.5 h-3.5 text-fg-dim flex-shrink-0" />
                        )}
                        <span className="font-mono text-xs font-semibold uppercase text-accent-primary">
                          {pane.agent}
                        </span>
                        {pane.profileAlias && (
                          <span className="text-[10px] font-mono text-accent-secondary">
                            [{pane.profileAlias}]
                          </span>
                        )}
                        <span className="text-[11px] text-fg-dim font-mono truncate" title={pane.cwd}>
                          {shortCwd}
                        </span>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </div>

          {/* Quick Command Suggestions */}
          <div className="space-y-1.5">
            <span className="text-[11px] font-mono text-fg-secondary block">
              Quick Suggestions
            </span>
            <div className="flex items-center gap-1.5 flex-wrap">
              {QUICK_COMMANDS.map((cmd) => (
                <button
                  type="button"
                  key={cmd}
                  onClick={() => setCommand(cmd)}
                  className="px-2 py-0.5 rounded bg-bg-card hover:bg-bg-hover border border-border-subtle text-fg-secondary hover:text-fg-primary text-[11px] font-mono transition-colors"
                >
                  {cmd}
                </button>
              ))}
            </div>
          </div>

          {/* Command Input */}
          <div className="space-y-1.5">
            <label className="block text-[11px] font-mono text-fg-secondary">
              Command or Prompt to Broadcast
            </label>
            <input
              type="text"
              value={command}
              onChange={(e) => setCommand(e.target.value)}
              placeholder="e.g. git status, npm test, or agent prompt..."
              autoFocus
              className="w-full px-3 py-2 bg-bg-card border border-border-subtle rounded-md text-xs font-mono text-fg-primary focus:outline-none focus:border-accent-primary transition-colors"
            />

            <div className="flex items-center justify-between pt-1">
              <label className="flex items-center gap-1.5 text-[11px] font-mono text-fg-muted cursor-pointer">
                <input
                  type="checkbox"
                  checked={appendEnter}
                  onChange={(e) => setAppendEnter(e.target.checked)}
                  className="rounded bg-bg-base border-border-muted text-accent-primary focus:ring-0"
                />
                <span>Execute immediately (Append Enter \r)</span>
              </label>
            </div>
          </div>

          {/* Footer CTA */}
          <div className="flex items-center justify-end gap-2 pt-2 border-t border-border-subtle">
            <button
              type="button"
              onClick={onClose}
              className="px-3 py-1.5 rounded-md text-fg-muted hover:text-fg-primary text-xs font-mono"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={!command.trim() || selectedPaneIds.length === 0}
              className="flex items-center gap-1.5 px-4 py-1.5 rounded-md bg-accent-primary hover:bg-accent-primary/90 text-bg-base font-mono font-semibold text-xs transition-all shadow-sm disabled:opacity-40 disabled:cursor-not-allowed"
            >
              <Send className="w-3.5 h-3.5" />
              <span>Broadcast ({selectedPaneIds.length})</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
