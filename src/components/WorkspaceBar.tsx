import React, { useState, useRef, useEffect } from 'react';
import { Plus, X, Edit2 } from 'lucide-react';
import { Workspace } from '../types';

interface WorkspaceBarProps {
  workspaces: Workspace[];
  activeWorkspaceId: string;
  onSwitchWorkspace: (id: string) => void;
  onNewWorkspace: () => void;
  onDeleteWorkspace: (id: string) => void;
  onRenameWorkspace?: (id: string, newName: string) => void;
}

export const WorkspaceBar: React.FC<WorkspaceBarProps> = ({
  workspaces,
  activeWorkspaceId,
  onSwitchWorkspace,
  onNewWorkspace,
  onDeleteWorkspace,
  onRenameWorkspace,
}) => {
  const [editingWsId, setEditingWsId] = useState<string | null>(null);
  const [editName, setEditName] = useState<string>('');
  const editInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (editingWsId && editInputRef.current) {
      editInputRef.current.focus();
      editInputRef.current.select();
    }
  }, [editingWsId]);

  const handleStartRename = (ws: Workspace, e: React.MouseEvent) => {
    e.stopPropagation();
    setEditingWsId(ws.id);
    setEditName(ws.name);
  };

  const handleFinishRename = () => {
    if (editingWsId && editName.trim() && onRenameWorkspace) {
      onRenameWorkspace(editingWsId, editName.trim());
    }
    setEditingWsId(null);
  };

  return (
    <div className="flex items-center gap-1 px-2 h-8 bg-bg-base border-b border-border-subtle select-none">
      <div className="flex items-center gap-1 overflow-x-auto no-scrollbar">
        {workspaces.map((ws, index) => {
          const isActive = ws.id === activeWorkspaceId;
          const isEditing = ws.id === editingWsId;
          const paneCount = Object.keys(ws.panes || {}).length;
          const shortcutKey = index < 9 ? `Alt+${index + 1}` : '';

          return (
            <div
              key={ws.id}
              onClick={() => !isEditing && onSwitchWorkspace(ws.id)}
              onDoubleClick={(e) => handleStartRename(ws, e)}
              className={`group relative flex items-center gap-1.5 px-2.5 py-1 rounded text-xs font-mono cursor-pointer transition-all duration-100 border ${
                isActive
                  ? 'bg-bg-surface text-fg-primary border-border-muted shadow-sm'
                  : 'bg-transparent text-fg-muted border-transparent hover:text-fg-secondary hover:bg-bg-card'
              }`}
            >
              {isEditing ? (
                <input
                  ref={editInputRef}
                  type="text"
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                  onBlur={handleFinishRename}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') handleFinishRename();
                    if (e.key === 'Escape') setEditingWsId(null);
                  }}
                  className="px-1 py-0 bg-bg-card border border-accent-primary rounded text-[11px] font-mono text-fg-primary focus:outline-none w-24"
                />
              ) : (
                <span
                  className="font-medium text-[11px] truncate max-w-[120px]"
                  title={`${ws.name} (Double-click to rename)`}
                >
                  {ws.name}
                </span>
              )}

              {paneCount > 0 && !isEditing && (
                <span
                  className={`px-1 py-0.2 rounded text-[9px] font-bold ${
                    isActive
                      ? 'bg-accent-primary/20 text-accent-primary'
                      : 'bg-bg-card text-fg-dim'
                  }`}
                >
                  {paneCount}
                </span>
              )}

              {shortcutKey && !isEditing && (
                <span className="hidden group-hover:inline-block text-[9px] text-fg-dim font-mono">
                  {shortcutKey}
                </span>
              )}

              {workspaces.length > 1 && !isEditing && (
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    onDeleteWorkspace(ws.id);
                  }}
                  className="opacity-0 group-hover:opacity-100 p-0.5 hover:text-accent-error rounded transition-opacity"
                  title="Close Workspace"
                >
                  <X className="w-2.5 h-2.5" />
                </button>
              )}

              {isActive && (
                <div className="absolute bottom-0 left-1 right-1 h-[2px] bg-accent-primary rounded-full" />
              )}
            </div>
          );
        })}

        <button
          onClick={() => onNewWorkspace()}
          title="New Workspace (Ctrl+Shift+N)"
          className="flex items-center gap-1 px-1.5 py-1 rounded text-xs font-mono text-fg-dim hover:text-fg-primary hover:bg-bg-card transition-colors"
        >
          <Plus className="w-3 h-3" />
        </button>
      </div>
    </div>
  );
};
